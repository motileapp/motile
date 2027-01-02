import AuthenticationServices
import Foundation
import MotileShared
import Observation
import UniformTypeIdentifiers

#if os(macOS)
import AppKit
#else
import GameController
import UIKit
#endif

enum Selection: Hashable {
    case draft(String)
    case thread(String)
}

/// A thread that hasn't been sent yet: where it will start and with what. Its text is in `drafts`.
struct ThreadDraft: Identifiable, Equatable, Codable {
    var id = UUID().uuidString
    var projectID: String?
    var model: String?
    /// The id of the account of the model's agent the thread starts with.
    var agentAccount: String?
    var effort: String?
    var access: Access = .full
    /// The thread starts in a new worktree, on a branch that starts from `base`.
    var worktree: Bool?
    var base: String?
    /// The thread of a removed server the new one goes on from.
    var from: ContinuedThread?
}

/// The stores of the windows, each with a copy of the drafts of its own.
final class WindowStores {
    /// Those of the open windows, and the first one's while its window is closed.
    let open = NSHashTable<AppStore>.weakObjects()
    /// What the windows of the last launch that haven't opened again yet showed.
    var reopening: Set<String>

    init(reopening: Set<String>) {
        self.reopening = reopening
    }
}

/// A thread of a server removed from the account, which a new thread goes on from on another
/// server, with all that happened in it.
struct ContinuedThread: Equatable, Codable {
    let origin: String
    let threadID: String
    let title: String
}

/// A draft as the sidebar lists it.
struct ListedDraft: Identifiable {
    let draft: ThreadDraft
    let preview: String
    /// Its first message is on its way to the server.
    var sending = false

    var id: String { draft.id }
}

/// A message on its way to its server, which the core keeps until the server has it, across lost
/// connections and restarts. A thread's first message goes under the id of its draft.
struct OutgoingMessage: Equatable {
    let id: String
    let serverID: String
    let threadID: String
    let startsThread: Bool
    let text: String
    let paths: [String]
    let attachments: [AttachedFile]
    let sentAt: Double
    /// Why it hasn't reached its server yet.
    let error: String?

    init(json: JSON) {
        id = json.string("id")
        serverID = json.string("server_id")
        threadID = json.string("thread_id")
        startsThread = json.object("new_thread") != nil
        text = json.string("text")
        paths = json["attachments"] as? [String] ?? []
        attachments = (json.object("shown") ?? [:]).objects("attachments").map(AttachedFile.init(json:))
        sentAt = json.double("sent_at")
        error = json.optionalString("error")
    }

    /// The message as it is sent, before the core has it.
    init(text: String, paths: [String], attachments: [AttachedFile], serverID: String, threadID: String, startsThread: Bool) {
        id = ""
        self.serverID = serverID
        self.threadID = threadID
        self.startsThread = startsThread
        self.text = text
        self.paths = paths
        self.attachments = attachments
        sentAt = Date().timeIntervalSince1970
        error = nil
    }

    /// What the core keeps with the message for the client to show it by.
    static func shown(_ attachments: [AttachedFile]) -> JSON {
        let files: [JSON] = attachments.map { file in
            var json: JSON = ["name": file.name, "video": file.video]
            json["media"] = file.media
            json["poster"] = file.poster
            return json
        }
        return ["attachments": files]
    }

    var preview: String { AppStore.preview(text: text, attachments: attachments.map(\.name)) ?? "" }

    var activity: Activity {
        var activity = Activity.starting
        activity.startedAt = sentAt
        return activity
    }
}

/// Where the command panel opens.
enum PanelPage: Hashable {
    /// Everything that can be done from here.
    case commands
    /// A question about the threads and the app, asked at once unless it is empty.
    case ask(String)
    /// The projects, to start a thread in one.
    case projects
    /// The projects, to choose the one the open draft works in.
    case draftProject
    /// The threads, to open one.
    case threads
    /// The servers, to add a project on one.
    case servers
    /// The ways to add a project on the server.
    case sources(String)
    case newProject(String)
    /// The repositories of the server's GitHub login, to clone one.
    case github(String)
    /// What GitHub needs on the server before its repositories can be listed.
    case githubSetup(String)
    /// The server's folders, to add one.
    case folder(String)
    /// The folders and images of the project's server, to make one its icon.
    case icon(String)
    /// A name, to make a bot with.
    case newBot
    /// The files of the open thread's folder, to open one.
    case files
    /// The lines of the open thread's folder's files that have what is typed.
    case contents
    /// System, light or dark.
    case appearance
    /// A time to write, or one of those it suggests, to snooze threads until.
    case snooze(CustomSnooze)
    /// The calendar, to snooze threads until a day of it. The Mac has a sheet for it instead.
    case snoozeDate(CustomSnooze)
}

/// A project that a server is making or cloning.
struct AddingProject: Equatable {
    let serverID: String
    let name: String
}

/// A server that is installing a new version of itself.
struct ServerUpdate: Equatable {
    /// The version it had when the update began.
    let from: String
    /// How much of the download has arrived, when the server knows how much there is.
    var fraction: Double?
    /// The new version is installed, and the server starts it once its agents have finished.
    var waiting = false
    /// The new version is installed and the server is starting it.
    var restarting = false
}

extension ServerUpdate {
    init(json: JSON, from: String) {
        self.from = from
        fraction = json.optionalDouble("percent").map { $0 / 100 }
        waiting = json.string("state") == "waiting"
        restarting = json.string("state") == "restarting"
    }
}

/// When an updated server restarts while its agents work.
enum RestartWhen: String {
    /// Once no agent works.
    case idle
    /// At once: the agents are stopped and their threads continue after the restart.
    case now
}

/// What the images and videos fetched from the servers take on this Mac, and what they may take.
struct MediaStorage: Equatable {
    let used: Int64
    let limit: Int64
}

struct UndoNotice: Equatable {
    enum Kind: Equatable {
        case archive(wasOpen: Bool)
        case snooze
        /// Bots or group chats put to rest, by their chats.
        case rest
        /// The draft, where it was among the drafts, and whether it was open.
        case discard(ThreadDraft, at: Int, wasOpen: Bool)
        /// Its threads are only deleted on their servers once the offer goes.
        case delete(wasOpen: Bool)
        /// The bot, by its ID, is only deleted on its server once the offer goes.
        case deleteBot(String, wasOpen: Bool)
        /// The group chat, by its ID, is only deleted on its server once the offer goes.
        case deleteGroup(String, wasOpen: Bool)
    }

    let kind: Kind
    let threadIDs: [String]
    let text: String
}

/// Everything the views show. It mirrors the core: commands go to it, and its events change the
/// state here. All of it is used on the main thread.
@Observable
final class AppStore {
    // Account
    private(set) var account = Account()
    /// Whether the core has sent what it remembers from last time. Until then the window is hidden.
    private(set) var ready = false
    private(set) var signingIn = false
    var signInError: String?
    private(set) var enrollToken: EnrollToken?
    private(set) var enrollTokenPending = false
    /// The account's gateway, as the core last said.
    private(set) var gateway = GatewayState()
    /// What has to be signed in again.
    private(set) var signIns: [NeededSignIn] = []
    /// How many views show the gateway, which the core stays connected to while any does.
    @ObservationIgnored var gatewayWatchers = 0
    /// The agent whose account's sign-in the gateway is asked to start, until it answers.
    var gatewaySignInStarting: Agent?
    /// The MCP server signing in again, whose card shows it pending.
    var mcpServerSigningIn: String?
    @ObservationIgnored var mcpServerSession: SignInSession?
    /// Each bot's Memory tab as it was left, by the bot.
    @ObservationIgnored var memories: [String: BotMemory] = [:]
    var showsAddServer = false
    /// The bucket the backup's sheet sets up or changes, while it is open.
    var editedBackup: EditedBackup?
    /// The relay its sheet sets, while it is open.
    var editedRelay: EditedRelay?
    /// The section of the settings open over the client, while they are.
    var settings: SettingsSection? {
        didSet { pageChanged() }
    }
    /// What the agents spent and what is left of their plans is open over the client.
    var showsUsage = false {
        didSet { pageChanged() }
    }
    /// What the usage shows, kept while it is closed so that it opens with what was last read.
    private(set) var usage = UsageModel()
    /// The group of settings a search picked, until its page has scrolled to it.
    var settingsTarget: String?
    /// What is typed in the settings' search.
    var settingsQuery = ""
    /// ⌘, asks the settings' search to take the keys, as it opens the settings with a keyboard.
    var settingsSearchFocusAsked = false
    /// The group or row a search opened, lit for a while to show what was found.
    private(set) var settingsLit: String?
    private var settingsLighting = 0
    /// A step `do.sh` gave the MCP Servers page on iOS: "add", "add <address>", "unfold <name>",
    /// "try <name>", "rename <name>", "key <name>", "remove <name>", "activity", "call".
    var mcpStep: String?
    /// The thread whose sidebar row `do.sh` has slid aside on iOS, to show what its swipe offers.
    var swipeStep: String?
    /// A step `do.sh` gave the viewer on iOS: "start", "tool <tool>", "ink <ink>", "inks", "draw <x> <y> …"
    /// through points in fractions of the image, "note <text>", "keep", "done", "cancel".
    var markupStep: String?
    /// The thread's settings are open over the client, where they aren't around the composer.
    /// The composer's picker on the Mac while it is open: the part of the composer it opened from.
    /// Closing it gives the keys back to the composer, which it opens from.
    var composerPicker: ComposerPickerPart? {
        didSet {
            guard composerPicker == nil, oldValue != nil else { return }
            focusComposer(composerPickerScope)
        }
    }
    /// The composer the picker opened from.
    var composerPickerScope = ComposerScope.main
    /// The composer whose thread the thread's settings sheet changes.
    var threadSettingsScope = ComposerScope.main
    /// Whether the picker's access menu is open over it.
    var composerAccessOpen = false
    /// The row of the picker's models that ⌘1 to ⌘9 asked for, until the picker takes it.
    var composerPickerJump: Int?
    var composerPickerProviderStep: Int?
    var showsThreadSettings = false
    /// Files are being dragged over the window.
    var dropTargeted = false
    /// Files are being dragged over the composer's text, which takes drops itself.
    var composerDropTargeted = false
    /// The branch picker is open. Its branches are `nil` until your server has listed them. On the
    /// Mac, closing it gives the keys back to the composer, which it opens from.
    var showsBranches = false {
        didSet {
            #if os(macOS)
            guard !showsBranches, oldValue else { return }
            composerFocus += 1
            #endif
        }
    }
    private(set) var listedBranches: Result<[Branch], CoreBridge.CoreError>?
    private var branchesProjectID: String?
    /// Each project's branches as last listed, which the picker opens on while it lists them again.
    private var knownBranches: [String: [Branch]] = [:]
    /// The project whose changes the commit sheet is open on, with the files it was opened with.
    var committingProject: Project?
    #if os(macOS)
    /// The threads the sheet to pick a snooze's date is open for.
    var snoozeDate: CustomSnooze?
    #endif
    /// The account the sign-in sheet signs in again, for the thread whose error asked.
    var signingInThread: ThreadSignIn?
    /// The update of a server that can't install it itself, shown with the command that does.
    var updatingByHand: UpdateByHand?
    private(set) var gitFiles: [ChangedFile] = []
    /// An action that pushes from the default branch, until the user says where it should happen.
    var pendingGit: PendingGit?
    /// A program asks to run a command, which waits for the user's answer.
    var programConfirm: ProgramConfirm?
    @ObservationIgnored private var answeredConfirms: Set<String> = []
    /// The stage a git action is at, by the checkout it runs in.
    private(set) var gitStages: [String: GitStage] = [:]
    /// The projects whose folders their servers are making git repositories.
    private(set) var initializingGit: Set<String> = []
    /// The `draftWorktreeKey`s whose base is being pulled.
    private(set) var pullingBases: Set<String> = []
    /// Each time a toast is shown is a new one, with its own `toastSerial`, and its time stops
    /// with it however it goes.
    private(set) var toast: Toast? {
        didSet {
            toastCountdown.cancel()
            if toast != nil { toastSerial += 1 }
        }
    }
    private(set) var toastSerial = 0
    private(set) var notice: Notice? {
        didSet {
            noticeCountdown.cancel()
            if notice != nil { noticeSerial += 1 }
        }
    }
    private(set) var noticeSerial = 0
    @ObservationIgnored private let toastCountdown = Countdown()
    @ObservationIgnored private let noticeCountdown = Countdown()
    /// What holds the toasts up: the pointer over one, or a finger dragging one.
    @ObservationIgnored private var toastHolds: Set<String> = []
    /// The row Show in Chat looks for, which the thread shows it looks for once that takes a moment.
    var finding: Finding?
    /// The accounts a limit reset is being used of, by their resets' target.
    private(set) var usingResets: Set<String> = []
    /// The servers whose toast was closed while they still can't be reached.
    @ObservationIgnored private var dismissedOutages: Set<String> = []
    /// What a new worktree starts at, like `origin/main`, by `draftWorktreeKey`.
    private(set) var worktreeStarts: [String: String] = [:]
    private(set) var panel: PanelPage?
    /// Counts the panel's openings, so that opening it again starts it over.
    private(set) var panelOpenings = 0
    /// The page the panel shows now, which may be past the one it opened on.
    @ObservationIgnored var panelShows: PanelPage?
    /// What the core last ranked for the command panel, and how many times it has, so that the
    /// panel hears a ranking that is the same as the one before.
    private(set) var panelRanking: PanelRanking?
    private(set) var panelRankings = 0
    /// The last answer to a question in a command panel, and how many came.
    private(set) var panelAnswer: PanelAnswer?
    private(set) var panelAnswers = 0
    /// What a server refused while the panel was adding a project.
    private(set) var panelNotice: String?
    /// Whether GitHub can be used on each server, as last heard.
    private(set) var github: [String: GitHubState] = [:]
    /// The GitHub repositories each server last listed, and why one couldn't.
    private(set) var repos: [String: [Repo]] = [:]
    private(set) var repoErrors: [String: String] = [:]
    /// The servers that are listing their repositories now.
    private(set) var listingRepos: Set<String> = []
    @ObservationIgnored private var reposListed: [String: Date] = [:]
    private(set) var addingProject: AddingProject?
    /// The folder the panel's new project would have, which is taken.
    private(set) var projectTaken: ProjectTaken?
    /// Counts up when a project has been made or cloned.
    private(set) var projectsAdded = 0
    /// The project just made or cloned, and what to do with it once the server has told about it.
    @ObservationIgnored private var awaitedProject: (id: String, arrived: (Project) -> Void)?
    /// The folder just added as a project, which the next thread starts in once the server has told about it.
    @ObservationIgnored private var awaitedFolder: (serverID: String, path: String)?
    /// Counts up when the composer should take the keyboard back.
    private(set) var composerFocus = 0

    /// Counts up when something asks the composer to take the keyboard, as a press in it does.
    private(set) var composerPress = 0

    func focusComposer() {
        composerPress += 1
    }

    /// Gives the composer back the keyboard the panel had, unless the panel stays over it: keys
    /// then go nowhere rather than to a composer out of sight.
    func focusComposerBesidePanel() {
        guard !rightPanel.isOpen || !(rightPanel.coversThread || rightPanel.isMaximized) else { return }
        focusComposer()
    }
    /// The skills that fit the word being typed in the composer, and the one lit.
    var skillMenu: SkillMenu?
    /// The composer the skill menu is of.
    var skillMenuScope = ComposerScope.main
    /// The composer that has the keys, for the shortcuts that send.
    @ObservationIgnored var typingIn = ComposerScope.main
    /// The chips of a draft the store wrote, read before it was put in, so that the composer shows
    /// them with the text and never its links as they are written.
    @ObservationIgnored var chippedDraft: (text: String, spans: [SkillSpan])?
    /// The main composer's text and the chips it shows, which the message sent from it shows at once.
    @ObservationIgnored var shownChips: (text: String, spans: [SkillSpan])?
    let skillHighlight = Highlight()
    /// The skill the composer's text puts in place of the word typed, once.
    var skillPick: SkillPick?
    /// The menu's skills are asked for and haven't come in a moment, the first time on a server.
    var skillMenuLoading = false
    @ObservationIgnored var skillMenusAsked = 0
    @ObservationIgnored var skillMenusAnswered = 0
    /// The menu of the word last typed is asked for and hasn't come.
    @ObservationIgnored var skillMenuAsking = false
    /// Nothing fit the word when last asked, so its menu isn't said to be loading as more is typed.
    @ObservationIgnored var skillMenuFitsNothing = false
    /// What a Return or Tab pressed before the menu came does once it has, with no skill to pick.
    @ObservationIgnored var skillPickWaiting: (() -> Void)?
    /// The word whose menu was put away, which stays away until another is typed.
    @ObservationIgnored var skillMenuDismissed: String?
    /// The text before the cursor the menu was last asked for, while it may be open.
    @ObservationIgnored var skillMenuTyped: String?
    /// Who answers what the open group chat's composer holds, when a skill it names changes that.
    var composerAnswering: GroupAnswering?
    /// Counts up when a thread or a draft is brought to the front, which puts away a sidebar
    /// that lies over it.
    private(set) var threadsShown = 0

    // Notifications
    /// This device's notification settings, as the core keeps them.
    private(set) var notificationSettings = NotificationSettings()
    /// How many threads wait for the user or have a reply the user hasn't seen, for the app's badge.
    private(set) var badgeCount = 0
    /// What every server's agents are doing, for the widgets.
    private(set) var work: [ServerWork] = []
    /// What shows the alerts the system shows, where the client does that itself.
    @ObservationIgnored var alertPresenter: AlertPresenting?

    // What the servers hold
    /// The account's servers, which threads start and go on on.
    private(set) var servers: [Server] = []
    /// The servers removed from the account, whose threads stay to read from the copies.
    private(set) var removedServers: [Server] = []
    /// The connected server taking over each removed server's bots, by the removed server's id.
    private(set) var restoringBots: [String: String] = [:]
    /// Each server's last round trip in milliseconds, apart from `servers`: it changes every
    /// few seconds, and only the servers' lines show it.
    private(set) var roundTrips: [String: Int] = [:]
    /// The account's S3 bucket, which every server backs up to and syncs through.
    private(set) var backup = Backup()
    /// The settings every server has on, those linked later too.
    private(set) var allServers = AllServers()
    /// Which servers command which, and where they sit on the links canvas.
    private(set) var serverLinks = ServerLinks()
    /// The thread whose move to another server is being chosen.
    var movingThread: MoveThreadChoice?
    /// The links canvas is shown over the whole screen, or the Mac's window.
    var linksFullScreen = false
    #if os(macOS)
    /// The Mac's links canvas, which the settings and the full screen show in turn.
    @ObservationIgnored private(set) lazy var linksCanvas = MainActor.assumeIsolated { LinksCanvasModel() }
    #endif
    private var serverUpdates: [String: ServerUpdate] = [:]
    /// What each server's machine does, as its dropdown last showed it.
    private(set) var serverStats: [String: ServerStats.Shown] = [:]
    private var statsPlaceholders: ServerStats.Placeholders?
    /// The server whose sheet of what its machine does is open, on iOS.
    var statsServerID: String?
    /// The server group whose sheet a chip opened on iOS.
    var chipServerGroupID: String?
    /// The model whose sheet is open, on iOS.
    var mentionedModel: MentionedModel?
    /// The thread whose details sheet is open, on iOS.
    var detailsThreadID: String?
    /// The group chat whose details sheet is open, on iOS.
    var detailsGroupID: String?
    /// The servers whose dropdown is open.
    @ObservationIgnored private var watchedStats: Set<String> = []
    /// Every server's projects as the core sent them, the removed servers' too.
    @ObservationIgnored private var everyProject: [Project] = []
    /// The folders the user added on the account's servers. "No project" of each server is in
    /// `noProjects`.
    private(set) var projects: [Project] = [] {
        didSet { indexProjects() }
    }
    /// The project of each of the account's servers that threads start in without one.
    private(set) var noProjects: [Project] = [] {
        didSet { indexProjects() }
    }
    /// The projects of the removed servers, which their threads are listed under.
    private(set) var removedProjects: [Project] = [] {
        didSet { indexProjects() }
    }
    private(set) var projectsByID: [String: Project] = [:]
    /// The projects of the account's servers and their "No project"s, by the key their copies share.
    private var projectsByKey: [String: [Project]] = [:]
    /// The threads the sidebar lists, by id.
    private(set) var threads: [String: ThreadInfo] = [:]
    /// The threads agents started, kept apart: they change many times a second while their agents
    /// work, and a view that looks up a listed thread doesn't hear of them.
    private(set) var startedThreads: [String: ThreadInfo] = [:]

    /// Every server's bots, by id.
    var bots: [String: BotInfo] = [:]
    /// The bot of each bot's chat, by the chat's id.
    @ObservationIgnored var botIDsByChat: [String: String] = [:]
    /// The bots as the sidebar lists them: the awake ones among the active threads, the ones that
    /// work among the working ones, and the sleeping ones on a shelf of their own.
    var activeBots: [BotInfo] = []
    var workingBots: [BotInfo] = []
    var sleepingBots: [BotInfo] = []
    /// The open bot, kept apart from `bots` so that the views that show it change with it alone.
    private(set) var selectedBot: BotInfo?
    /// The faces the New Bot page offers, once the core has drawn them.
    var botFaces: [BotShape: FaceDrawing] = [:]
    /// The bot being made, on the New Bot page or sheet.
    var newBot: NewBot?
    /// The bot whose settings are open.
    var editingBotID: String?
    /// The bot whose @mention chip was tapped, which its sheet shows on iOS.
    var chipBotID: String?
    /// The bot whose routine form is open.
    var routineBotID: String?
    /// The routine that form changes; none when it makes a new one.
    var editingRoutineID: String?
    /// The bot that waits for the user to say it may be deleted.
    var deletingBot: BotInfo?
    /// The bot's page that is open, beside its chat on a Mac and over it on a phone.
    var openPage: OpenPage?
    /// The page each bot's chat was left on, by bot, which it opens on again.
    @ObservationIgnored var leftPages: [String: String] = [:]
    /// Every server's group chats, by id, listed beside the bots.
    var groups: [String: GroupInfo] = [:]
    @ObservationIgnored var groupIDsByChat: [String: String] = [:]
    var activeGroups: [GroupInfo] = []
    var workingGroups: [GroupInfo] = []
    var sleepingGroups: [GroupInfo] = []
    /// The open group chat.
    private(set) var selectedGroup: GroupInfo?
    /// The group chat being made, in the New Group Chat picker.
    var newGroup: NewGroup?
    /// The group chat whose settings are open.
    var editingGroupID: String?
    /// The group chat that waits for the user to say it may be deleted.
    var deletingGroup: GroupInfo?

    /// A thread by its id, a listed one, one an agent started, a bot's chat or a group chat's.
    func anyThread(_ id: String) -> ThreadInfo? {
        threads[id] ?? startedThreads[id] ?? botIDsByChat[id].flatMap { bots[$0]?.chat } ?? groupIDsByChat[id].flatMap { groups[$0]?.chat }
    }

    /// The agents the thread's agent has started: the open thread's as they come, another's as it
    /// showed them last, and the open one's too until they come again. `agents` is read first, as
    /// the only one observed: a list kept for a thread that isn't open is drawn again once it is.
    func agents(of threadID: String) -> [AgentInfo] {
        let open = agents
        guard threadID != transcript.threadID || open.isEmpty else { return open }
        return lastAgents[threadID] ?? []
    }

    private var everyThread: [String: ThreadInfo] { threads.merging(startedThreads) { listed, _ in listed } }
    /// The threads as the sidebar lists them, kept in order as they change so that it never sorts them.
    private(set) var activeThreads: [ThreadInfo] = []
    private(set) var workingThreads: [ThreadInfo] = []
    private(set) var snoozedThreads: [ThreadInfo] = []
    private(set) var archivedThreads: [ThreadInfo] = []
    /// Whether working threads have a shelf of their own, or stay among the active ones.
    var workingShelf: Bool {
        get { preferences.bool(AppStore.workingShelfKey, or: true) }
        set {
            preferences.set(AppStore.workingShelfKey, newValue)
            setThreads(everyThread)
            setBots(bots)
        }
    }
    static let workingShelfKey = "sidebar.workingShelf"
    /// Whether a shelf is open, by its key, as the sidebar keeps it. The snoozed and the archived
    /// threads' are closed until the user opens them.
    func shelfExpanded(_ key: String) -> Bool {
        defaults.object(forKey: key) as? Bool ?? ![AppStore.snoozedExpandedKey, AppStore.archivedExpandedKey].contains(key)
    }
    static let botsExpandedKey = "sidebar.botsExpanded"
    static let threadsExpandedKey = "sidebar.threadsExpanded"
    static let workingExpandedKey = "sidebar.workingExpanded"
    static let sleepingExpandedKey = "sidebar.sleepingExpanded"
    static let snoozedExpandedKey = "sidebar.snoozedExpanded"
    static let archivedExpandedKey = "sidebar.doneExpanded"
    /// After how many days of quiet a thread the user read is archived, 0 never. The core archives them.
    var autoArchiveDays: Int {
        get { preferences.int(AppStore.autoArchiveDaysKey) ?? 7 }
        set { preferences.set(AppStore.autoArchiveDaysKey, newValue) }
    }
    static let autoArchiveDaysKey = "threads.autoArchiveDays"
    /// Whether a finished turn ends with the files it changed. The core leaves them out itself.
    var showsTurnChanges: Bool {
        get { preferences.bool(AppStore.turnChangesKey, or: true) }
        set { preferences.set(AppStore.turnChangesKey, newValue) }
    }
    static let turnChangesKey = "transcript.turnChanges"
    /// The threads the sidebar lists above its shelf, in its order.
    var listedThreads: [ThreadInfo] { activeThreads + workingThreads }
    var allThreads: [ThreadInfo] { activeThreads + workingThreads + snoozedThreads + archivedThreads }

    // The open thread
    /// Always a draft or a thread; `loadPreferences` opens the first draft.
    private(set) var selection: Selection = .draft("") {
        didSet {
            refreshDraftPreviews()
            if selection != oldValue { dictation.left(.main) }
            keepSelection()
            showSelectedThread()
            pageChanged()
        }
    }
    /// The open thread and the one whose agent started it, kept apart from `threads` so that the
    /// views that show them change with them alone, not with every thread.
    private(set) var selectedThread: ThreadInfo?
    private(set) var parentThread: ThreadInfo?
    private(set) var activity = Activity() {
        didSet {
            guard oldValue.running, !activity.running, oldValue != startedBySending, let open = openThreadID else { return }
            keepFollowUp(open)
        }
    }
    /// How far the questions of each tool call that asks some are answered, by its id.
    var questionAnswers: [String: QuestionAnswers] = [:]
    private(set) var transcriptIsEmpty = true
    /// The open thread's rows take long to come, and nothing is shown in their place.
    private(set) var transcriptIsLoading = false
    /// The agents the open thread's agent has started, in the order it started them.
    private(set) var agents: [AgentInfo] = []
    /// The images and videos of the threads open, as far as the core has sent them.
    var threadMedia: [String: ThreadMedia] = [:]
    /// The highlights of the threads whose Highlights tab was shown since they were opened.
    var threadHighlights: [String: ThreadHighlights] = [:]
    /// Those around the one the viewer shows, when it was opened from the thread.
    @ObservationIgnored var viewerMedia: ThreadMedia?
    /// The agents each thread showed last, for the lists kept of threads that aren't open.
    @ObservationIgnored private var lastAgents: [String: [AgentInfo]] = [:]
    /// The drafts whose first message is on its way, until the client has the thread it started.
    private(set) var sendingDrafts: [String: OutgoingMessage] = [:]
    /// The messages on their way to their servers, as the core keeps them.
    @ObservationIgnored private(set) var outbox: [OutgoingMessage] = []
    /// The agent shown at work since a message was sent to it, until its server says how it is.
    @ObservationIgnored private var startedBySending: Activity?
    /// The error of each message of the outbox that was shown, so that it is shown once.
    @ObservationIgnored private var shownOutboxErrors: [String: String] = [:]
    /// The message of the outbox the open thread shows on its way since the client restarted, or
    /// since its rows were replaced.
    @ObservationIgnored private var restoredPendingID: String?
    /// The threads drafts started under another id than theirs, with their drafts.
    @ObservationIgnored private var awaitedThreads: [String: String] = [:]
    var errorMessage: String?
    /// The stop that waits for the user to say it may end the agents a thread started.
    var stopping: StopQuestion?
    /// The goal that waits for the user to say it may be cleared.
    var clearingGoal: ClearGoalQuestion?
    /// What the user is asked before the thread is deleted, with what it takes with it. A long one
    /// asks for words to be typed.
    func deletion(_ thread: ThreadInfo) -> Confirmation {
        let inWorktree = project(thread.projectID)?.seen(from: thread).worktree != nil
        return Confirmation(
            title: "Delete “\(thread.title)”?",
            message: inWorktree
                ? "Its worktree and the uncommitted changes there are deleted too. Its branch stays."
                : "The files the agent changed stay as they are.",
            answers: [Answer(title: "Delete", variant: .danger) { self.delete(thread) }],
            typed: thread.long ? "I want to delete this thread" : nil
        )
    }
    func alert(_ error: CoreBridge.CoreError) {
        errorMessage = error.message
    }
    /// The error's first sentence as the alert's title, and the rest below it.
    var errorAlert: (title: String, detail: String) {
        let message = errorMessage ?? ""
        let sentences = message.split(separator: ". ", maxSplits: 1)
        guard let first = sentences.first, first.count <= 60, !first.contains("\n") else {
            return ("Something went wrong", message)
        }
        let title = first.hasSuffix(".") ? first.dropLast() : first
        return (String(title), sentences.count > 1 ? String(sentences[1]) : "")
    }
    private(set) var threadDrafts: [ThreadDraft] = [] {
        didSet { refreshDraftPreviews() }
    }
    /// What the drafts that aren't open say, by draft. The lists read this and not `drafts`, which
    /// changes with every key typed.
    private(set) var draftPreviews: [String: String] = [:]
    /// What the open draft said when it was opened, if it said anything. Its row in the sidebar
    /// shows this, so the sidebar doesn't change while the draft is being written.
    private(set) var openedDraftPreview: String? {
        didSet { if isPrimary { defaults.set(openedDraftPreview, forKey: "openedDraftPreview") } }
    }
    private(set) var undo: UndoNotice?
    /// The thread the sidebar brings into sight, opening its shelf if it is on one: the one its
    /// pull request's end last archived, the one opened from the search, or the one just started.
    /// It stays until another is opened.
    var revealedThreadID: String?
    /// The row the keys last opened, which the sidebar keeps in sight until another is opened.
    var steppedTo: Selection?
    /// Unknown until Settings asks for it.
    private(set) var mediaStorage: MediaStorage?
    /// The core's log, `client.log` in the data folder.
    private(set) var logFile: URL?
    private(set) var drafts: [String: String] = [:]
    /// Keeps them, for every window's store.
    @ObservationIgnored let draftTexts: DraftTexts
    var attachmentsByKey: [String: [Attachment]] = [:] {
        didSet {
            dropEmptyFollowUps()
            refreshDraftPreviews()
        }
    }
    /// The attachments whose marks their composers are yet to put in.
    private(set) var addedMarks: Set<String> = []
    /// The threads whose message was begun while a turn ran, which sending it doesn't leave.
    @ObservationIgnored private(set) var followUps: Set<String> = []
    /// The images and videos the viewer has open over the window.
    private(set) var viewing: Viewing?
    /// The viewer goes on among all of the thread's images and videos once the core says where the
    /// one it opened is among them.
    /// Told as soon as the viewer opens, so that it starts moving in the frame after the tap.
    @ObservationIgnored var opensViewer: (() -> Void)?
    /// An HtmlView's page open over the window.
    private(set) var expandedPage: ExpandedPage?

    /// Counts up when the folder the open thread works in may have changed: a turn ended there,
    /// or git did something.
    private(set) var workspaceVersion = 0
    /// The keyboard shortcuts, as the core read them from `keybindings.json` and the defaults.
    private(set) var shortcuts = Shortcuts()
    /// The keys that open the sidebar's first threads are held, so their rows show them.
    var showsJumpHints = false
    /// Asks the sidebar's search field to take the keys and select what it has.
    var searchFocusRequests = 0
    /// What the sidebar's threads are searched for. Their messages are searched on the servers.
    var threadSearch = "" {
        didSet {
            guard threadSearch != oldValue else { return }
            core.send("search_threads", ["query": threadSearch])
        }
    }
    private(set) var messageSearch = MessageSearch()

    let updater: AppUpdater
    let rightPanel = RightPanel()
    /// The servers' screens the views show.
    let screen = ScreenModel()
    let terminals = TerminalsModel()
    let dictation = DictationModel()
    /// The pages behind and ahead of this one, for Go Back and Go Forward.
    var history = PageHistory()
    @ObservationIgnored var pageCheckPending = false
    let linear = Linear()
    let ricrac = Ricrac()
    /// The settings alike on every device of the account.
    let preferences: Preferences
    @ObservationIgnored let core: CoreBridge
    /// The store of the first window, which started the core and keeps what is the app's alone:
    /// the updater, the system's notifications, the badge. Another window's store has none.
    @ObservationIgnored let isPrimary: Bool
    /// Brings forward the window that has the thread open, in place of opening it here too.
    @ObservationIgnored var showsElsewhere: ((String) -> Bool)?
    /// Whether this store's window is the one in front, or the last one that was.
    @ObservationIgnored var isFront: () -> Bool = { true }
    /// Opens another window, where the platform has windows and the user allows several.
    @ObservationIgnored var opensWindow: (() -> Void)?
    /// What the window shows to open again at the next launch changed.
    @ObservationIgnored var selectionKept: (() -> Void)?
    @ObservationIgnored private let windows: WindowStores
    /// The drafts as this store last read or saved them. Of one it hasn't changed since, what
    /// another window's store saved is newer.
    @ObservationIgnored private var knownDrafts: [String: ThreadDraft] = [:]
    @ObservationIgnored private var becameActive: NSObjectProtocol?
    @ObservationIgnored let transcript = TranscriptModel()
    let find = FindState()
    /// The code view whose code or find bar has the keys, which ⌘F finds in instead of the thread.
    @ObservationIgnored weak var codeFindWithKeys: CodeFind?
    /// What the agent did that the right panel shows.
    @ObservationIgnored let agentTranscript = TranscriptModel()
    /// The side chat the right panel shows.
    var sideChat: SideChat?
    /// The side chat whose composer is to take the keys once the panel shows it.
    @ObservationIgnored var sideChatToFocus: String?
    /// What a chip points at in a side chat the panel is about to show.
    @ObservationIgnored var quoteToReveal: QuoteLink?
    /// A fork that is shown as soon as its server told of it.
    @ObservationIgnored var forkToOpen: String?
    @ObservationIgnored private var signInSession: SignInSession?
    @ObservationIgnored private let lifecycle = Lifecycle()
    @ObservationIgnored private let engagement = Engagement()
    @ObservationIgnored private var undoTimer: Timer?
    @ObservationIgnored private var undoHeld = false
    /// Something was typed since the offer to undo came, so ⌘Z is the text's again.
    @ObservationIgnored private var typedSinceUndo = false
    @ObservationIgnored private var undoEndsAt = Date.distantFuture
    /// The servers of the threads deleted here that their servers haven't deleted yet: hidden while
    /// the offer to undo it lasts, and until their servers are connected after it.
    @ObservationIgnored private var deletions: [String: String] = [:] {
        didSet { defaults.set(deletions, forKey: "deletions") }
    }
    /// The deleted threads as their servers last had them, to bring back on undo.
    @ObservationIgnored private var deletedThreads: [String: ThreadInfo] = [:]
    /// The servers of the bots and the group chats deleted here, hidden as the threads are.
    @ObservationIgnored var botDeletions: [String: String] = [:] {
        didSet { defaults.set(botDeletions, forKey: "botDeletions") }
    }
    @ObservationIgnored var groupDeletions: [String: String] = [:] {
        didSet { defaults.set(groupDeletions, forKey: "groupDeletions") }
    }
    /// The deleted bots and group chats as their servers last had them, to bring back on undo.
    @ObservationIgnored var deletedBots: [String: BotInfo] = [:]
    @ObservationIgnored var deletedGroups: [String: GroupInfo] = [:]
    @ObservationIgnored private var sendingDeletions: Set<String> = []
    @ObservationIgnored private var openThreadID: String?
    @ObservationIgnored private let defaults: UserDefaults
    /// The thread that was open when the client was last closed, until it has been opened again.
    @ObservationIgnored private var lastSelection: String? {
        didSet { keepSelection() }
    }
    /// What the window opens again at the next launch: the thread it waits to open, or what it shows.
    var keptSelection: String { lastSelection ?? draftKey }
    /// `lastSelection` was asked for from outside, by a widget or a notification, so it opens over any draft.
    @ObservationIgnored private var selectionAsked = false
    /// The thread whose composer takes the keyboard once it shows, as a widget's box to write in asks.
    var composeAsked: String?
    /// The draft whose server wasn't known yet when it was given its server's last choices.
    @ObservationIgnored private var draftAwaitingServer: String?

    /// With `reopening`, the windows of the last launch that open again beside this one show those.
    init(defaults: UserDefaults = .standard, draftTexts: DraftTexts = DraftTexts(), reopening: [String] = []) {
        self.defaults = defaults
        self.draftTexts = draftTexts
        windows = WindowStores(reopening: Set(reopening))
        preferences = Preferences(defaults: defaults)
        core = CoreBridge()
        isPrimary = true
        updater = AppUpdater()
        setUp()
        updater.onFound = { [weak self] asked in
            self?.tellServersOfRelease()
            self?.showServerUpdates(asked: asked)
        }
    }

    /// The store of another window, on the core of the first one's.
    /// With `restoring`, it opens again what a window of the last launch showed.
    init(beside primary: AppStore, restoring: String? = nil) {
        defaults = primary.defaults
        draftTexts = primary.draftTexts
        windows = primary.windows
        preferences = Preferences(defaults: defaults)
        core = CoreBridge(beside: primary.core)
        isPrimary = false
        updater = primary.updater
        logFile = primary.logFile
        setUp(restoring: restoring)
    }

    private func setUp(restoring: String? = nil) {
        preferences.store = self
        loadPreferences(restoring: restoring)
        windows.open.add(self)
        rightPanel.store = self
        SkillChip.threadIcon = { [weak self] in self?.chipIcon(ofThread: $0) }
        SkillChip.memberFace = { [weak self] in self?.bots[$0].map { ($0.drawing, $0.color) } }
        screen.store = self
        terminals.store = self
        dictation.store = self
        linear.store = self
        ricrac.store = self
    }

    // MARK: Starting

    func start() {
        core.decode = { [weak self] event in self?.decode(event) }
        let environment = ProcessInfo.processInfo.environment
        let dataDir = environment["MOTILE_DATA_DIR"] ?? Self.dataFolder()
        logFile = URL(filePath: dataDir).appending(path: "client.log")
        let bundled = Bundle.main.object(forInfoDictionaryKey: "MotileAuthURL") as? String
        let authURL = environment["MOTILE_AUTH_URL"] ?? bundled.flatMap { $0.isEmpty ? nil : $0 } ?? "https://auth.motile.app"
        var config: JSON = [
            "data_dir": dataDir,
            "auth_url": authURL,
            "device_name": Platform.deviceName,
            "platform": Platform.name,
            "local_only": environment["MOTILE_LOCAL"] == "1",
            "client": Platform.client,
        ]
        if let address = environment["MOTILE_SERVER_ADDR"] { config["direct_addr"] = address }
        // `key=address,…`: each server at an address of its own, where the dev stack runs two.
        if let addresses = environment["MOTILE_SERVER_ADDRS"] {
            let pairs = addresses.split(separator: ",").compactMap { pair -> (String, Any)? in
                let parts = pair.split(separator: "=", maxSplits: 1).map(String.init)
                guard parts.count == 2 else { return nil }
                return (parts[0], parts[1])
            }
            config["direct_addrs"] = Dictionary(pairs, uniquingKeysWith: { first, _ in first })
        }
        #if os(iOS)
        // A phone has less room for the images and videos it keeps than a Mac.
        config["media_limit"] = 500_000_000
        #endif
        if !core.start(config: config) {
            errorMessage = "Motile couldn't start. Its data folder may not be writable."
        }
        let seeds = Preferences.seeds(from: defaults)
        if !seeds.isEmpty { core.send("seed_preferences", ["preferences": seeds]) }
        if environment["MOTILE_DEMO"] != "1" { updater.start() }
        lifecycle.start(self)
        engagement.start(self)
        #if os(iOS)
        watchKeyboard()
        #endif
        followBecomingActive()
    }

    /// Starts the store of another window: the core tells it the account as it is now.
    func startBeside() {
        core.decode = { [weak self] event in self?.decode(event) }
        core.replay()
        followBecomingActive()
    }

    private func followBecomingActive() {
        becameActive = NotificationCenter.default.addObserver(forName: Platform.becameActive, object: nil, queue: .main) { [weak self] _ in
            self?.markOpenThreadSeen()
            self?.core.send("reload_keybindings")
            self?.readGit(fetch: true)
            self?.readWorktreeStart(fetch: true)
        }
    }

    /// The window is closed: the threads it had open are left for the other windows to open. The
    /// first window's store keeps what it shows, for its window opening again; another's is done,
    /// and with it a draft it leaves empty, unless the next launch opens the window again.
    func windowClosed(opensAgain: Bool = false) {
        leaveSideChat()
        leaveOpenThread()
        guard !isPrimary else { return }
        if let becameActive { NotificationCenter.default.removeObserver(becameActive) }
        core.detach()
        windows.open.remove(self)
        guard !opensAgain, let draft = selectedDraft, isLeftEmpty(draft), !usedElsewhere(draft) else { return }
        save(savedThreadDrafts().filter { $0.id != draft.id })
    }

    /// The first window opened again: it shows its thread again, or a new draft where another
    /// window has that thread open now.
    func windowReopened() {
        takeLatest(draftKey)
        guard case .thread(let id) = selection else { return }
        guard !core.elsewhere(id) else { return openEmptyDraft() }
        select(selection)
    }

    /// Whether this store's window shows the thread.
    func shows(_ threadID: String) -> Bool {
        openThreadID == threadID || sideChat?.threadID == threadID
    }

    #if os(iOS)
    /// Shows the commands' keys only while a keyboard is connected to press them.
    private func watchKeyboard() {
        shortcuts.shown = GCKeyboard.coalesced != nil
        for (name, connected) in [(Notification.Name.GCKeyboardDidConnect, true), (.GCKeyboardDidDisconnect, false)] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                self?.shortcuts.shown = connected
            }
        }
    }
    #endif

    /// Where the core keeps the device's key, the copy of the threads and the fetched files.
    private static func dataFolder() -> String {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        guard let folder = support?.appending(path: "Motile", directoryHint: .isDirectory) else { return NSTemporaryDirectory() }
        #if os(iOS)
        // The key is this device's alone: a backup restored on another one must not bring it.
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var excluded = folder
        try? excluded.setResourceValues(values)
        #endif
        return folder.path
    }

    // MARK: Events

    /// Runs off the main thread: reads the event and returns what to do with it on the main thread.
    func decode(_ event: JSON) -> (() -> Void)? {
        switch event.string("type") {
        case "keybindings":
            var shortcuts = Shortcuts(json: event.object("keybindings") ?? [:])
            return { [weak self] in
                guard let self else { return }
                shortcuts.shown = self.shortcuts.shown
                guard self.shortcuts != shortcuts else { return }
                self.shortcuts = shortcuts
            }
        case "thread_search":
            let search = MessageSearch(json: event)
            return { [weak self] in
                guard let self, self.messageSearch != search else { return }
                self.messageSearch = search
            }
        case "panel":
            let ranking = PanelRanking(json: event)
            return { [weak self] in
                self?.panelRanking = ranking
                self?.panelRankings += 1
            }
        case "panel_answer":
            let answer = PanelAnswer(json: event)
            return { [weak self] in
                self?.panelAnswer = answer
                self?.panelAnswers += 1
            }
        case "account":
            let account = Account(json: event.object("account") ?? [:])
            return { [weak self] in self?.apply(account) }
        case "preferences":
            let preferences = event.object("preferences") ?? [:]
            return { [weak self] in self?.apply(preferences: preferences) }
        case "restored":
            return { [weak self] in
                self?.ready = true
                self?.dropEmptyDrafts()
                self?.ensureDraftProject()
            }
        case "outbox":
            let messages = event.objects("messages").map(OutgoingMessage.init(json:))
            return { [weak self] in self?.apply(outbox: messages) }
        case "sent":
            let (messageID, threadID) = (event.string("message_id"), event.string("thread_id"))
            let draftID = event.optionalString("draft_id")
            return { [weak self] in self?.sent(messageID, threadID: threadID, draftID: draftID) }
        case "unsent":
            let message = OutgoingMessage(json: event.object("message") ?? [:])
            let error = event.string("error")
            return { [weak self] in
                self?.putBack(message)
                self?.errorMessage = error
            }
        case "servers":
            let objects = event.objects("servers")
            let servers = objects.map { Server(json: $0) }
            let roundTrips = Dictionary(
                objects.compactMap { server in (server["rtt_ms"] as? NSNumber).map { (server.string("id"), $0.intValue) } },
                uniquingKeysWith: { first, _ in first })
            return { [weak self] in
                guard let self else { return }
                if self.roundTrips != roundTrips { self.roundTrips = roundTrips }
                self.apply(servers: servers)
            }
        case "server_path":
            let (serverID, path) = (event.string("server_id"), event.optionalString("path"))
            let roundTrip = (event["rtt_ms"] as? NSNumber)?.intValue
            return { [weak self] in self?.apply(path: path, roundTrip: roundTrip, serverID: serverID) }
        case "backup":
            let backup = Backup(json: event.object("backup") ?? [:])
            return { [weak self] in
                guard let self, self.backup != backup else { return }
                self.backup = backup
            }
        case "all_servers":
            let allServers = AllServers(json: event.object("all_servers") ?? [:])
            return { [weak self] in
                guard let self, self.allServers != allServers else { return }
                self.allServers = allServers
            }
        case "server_links":
            let links = ServerLinks(json: event.object("links") ?? [:])
            return { [weak self] in
                guard let self, self.serverLinks != links else { return }
                self.serverLinks = links
            }
        case "threads":
            let serverID = event.string("server_id")
            let threads = event.objects("threads").map { ThreadInfo(json: $0) }
            return { [weak self] in self?.apply(threads: threads, serverID: serverID) }
        case "threads_changed":
            let serverID = event.string("server_id"), gone = event.strings("gone")
            let changed = event.objects("threads").map { ThreadInfo(json: $0) }
            return { [weak self] in self?.apply(changed: changed, gone: gone, serverID: serverID) }
        case "thread_upsert":
            let thread = ThreadInfo(json: event.object("thread") ?? [:])
            return { [weak self] in self?.upsert(thread) }
        case "thread_deleted":
            let threadID = event.string("thread_id")
            return { [weak self] in self?.removeThread(threadID) }
        case "bots":
            let serverID = event.string("server_id")
            let bots = event.objects("bots").map(BotInfo.init(json:))
            return { [weak self] in self?.apply(bots: bots, serverID: serverID) }
        case "groups":
            let serverID = event.string("server_id")
            let groups = event.objects("groups").map(GroupInfo.init(json:))
            return { [weak self] in self?.apply(groups: groups, serverID: serverID) }
        case "group_upsert":
            let group = GroupInfo(json: event.object("group") ?? [:])
            return { [weak self] in self?.upsert(group) }
        case "group_deleted":
            let groupID = event.string("group_id")
            return { [weak self] in self?.removeGroup(groupID) }
        case "bot_upsert":
            let bot = BotInfo(json: event.object("bot") ?? [:])
            return { [weak self] in self?.upsert(bot) }
        case "bot_deleted":
            let botID = event.string("bot_id")
            return { [weak self] in self?.removeBot(botID) }
        case "projects":
            let serverID = event.string("server_id")
            let projects = event.objects("projects").map { Project(json: $0, serverID: serverID) }
            return { [weak self] in self?.apply(projects: projects, serverID: serverID) }
        case "skills_changed":
            let (serverID, projectID) = (event.string("server_id"), event.string("project_id"))
            return { [weak self] in self?.skillsChanged(serverID: serverID, projectID: projectID) }
        case "server_stats":
            let serverID = event.string("server_id")
            let shown: ServerStats.Shown = event.object("stats").map { .shown(ServerStats(json: $0)) } ?? .unknown
            return { [weak self] in
                guard let self, self.watchedStats.contains(serverID), self.serverStats[serverID] != shown else { return }
                self.serverStats[serverID] = shown
            }
        case "screen":
            let shown = ScreenShown(json: event.object("screen") ?? [:])
            return { [weak self] in self?.screen.received(shown) }
        case "screen_clipboard":
            let screenID = event.string("screen_id"), text = event.string("text")
            return { [weak self] in self?.screen.copied(text, on: screenID) }
        case "terminal":
            let terminal = TerminalEvent(json: event.object("terminal") ?? [:])
            return { [weak self] in self?.terminals.received(terminal) }
        case "voice_settings":
            let settings = VoiceSettings(json: event)
            return { [weak self] in self?.dictation.received(settings: settings) }
        case "voice_models":
            let models = VoiceModels(json: event)
            let machine = event.optionalString("machine")
            return { [weak self] in self?.dictation.received(models: models, machine: machine) }
        case "voice_providers":
            let providers = event.objects("providers").map(VoiceProvider.init)
            let server = event.string("server")
            return { [weak self] in self?.dictation.received(providers: providers, server: server) }
        case "voice_project_words":
            let key = DictationModel.wordsKey(server: event.string("server"), project: event.string("project"))
            let words = VoiceWord.list(event.objects("words"))
            return { [weak self] in self?.dictation.projectWords[key] = words }
        case "voice_text":
            let session = event.string("session")
            let text = event.string("text")
            return { [weak self] in self?.dictation.received(text: text, session: session) }
        case "voice_phase":
            let session = event.string("session")
            let cleaningUp = event.string("phase") == "cleaning_up"
            return { [weak self] in self?.dictation.received(cleaningUp: cleaningUp, session: session) }
        case "stats_placeholders":
            let placeholders = ServerStats.Placeholders(
                loading: ServerStats(json: event.object("loading") ?? [:]), unknown: ServerStats(json: event.object("unknown") ?? [:])
            )
            return { [weak self] in self?.statsPlaceholders = placeholders }
        case "server_update":
            let serverID = event.string("server_id")
            let (received, total) = (event.double("received"), event.optionalDouble("total"))
            let waiting = event.bool("waiting")
            return { [weak self] in
                guard !waiting else {
                    self?.serverUpdates[serverID]?.waiting = true
                    return
                }
                self?.serverUpdates[serverID]?.fraction = total.flatMap { $0 > 0 ? received / $0 : nil }
            }
        case "git_progress":
            let (projectID, threadID) = (event.string("project_id"), event.optionalString("thread_id"))
            let stage = GitStage(rawValue: event.string("stage")) ?? .unknown
            return { [weak self] in
                guard let self, let project = self.project(projectID) else { return }
                let checkoutID = (threadID.flatMap { self.anyThread($0) }.map { project.seen(from: $0) } ?? project).checkoutID
                guard self.gitStages[checkoutID] != nil else { return }
                self.gitStages[checkoutID] = stage
            }
        case "upload_progress":
            let (key, sent, size) = (event.string("key"), event.double("sent"), event.double("size"))
            guard size > 0 else { return nil }
            return { [weak self] in
                self?.changeAttachment(key) { attachment in
                    guard case .uploading = attachment.state else { return }
                    attachment.state = .uploading(sent / size)
                }
            }
        case "media_progress":
            let (id, received, size) = (event.string("id"), event.double("received"), event.double("size"))
            guard size > 0 else { return nil }
            return {
                let progress: [String: Any] = ["id": id, "fraction": received / size]
                NotificationCenter.default.post(name: .mediaProgress, object: nil, userInfo: progress)
            }
        case "rows":
            let threadID = event.string("thread_id")
            guard ShownThreads.contains(threadID) else { return nil }
            let (reset, start, remove) = (event.bool("reset"), event.int("start"), event.int("remove"))
            let timeAfter = (event["time_after"] as? NSNumber)?.doubleValue
            let rows = event.objects("rows").compactMap { RowModel(json: $0, chat: timeAfter != nil) }
            let earlier = event.bool("earlier")
            let at = TranscriptPlace(json: event["at"] as? [String: Any])
            let loading = event.bool("loading")
            return { [weak self] in
                guard let self else { return }
                if let sideChat = self.sideChat, sideChat.threadID == threadID {
                    sideChat.transcript.apply(reset: reset, start: start, remove: remove, rows: rows, earlier: earlier, at: at)
                }
                guard self.transcript.threadID == threadID else { return }
                self.transcript.apply(
                    reset: reset, start: start, remove: remove, rows: rows, earlier: earlier, at: at, timeAfter: timeAfter,
                    loading: loading
                )
                if reset { self.restorePending() }
                self.showWhatLoaded()
                let turns = self.transcript.turns
                if self.rightPanel.turns != turns { self.rightPanel.turns = turns }
            }
        case "found":
            return takeFound(event)
        case "reveal":
            return takeReveal(event)
        case "thread_media":
            return takeThreadMedia(event)
        case "thread_highlights":
            return takeThreadHighlights(event)
        case "agents":
            let threadID = event.string("thread_id")
            let agents = event.objects("agents").map { AgentInfo(json: $0) }
            return { [weak self] in
                guard let self, self.transcript.threadID == threadID else { return }
                self.lastAgents[threadID] = agents
                if self.agents != agents { self.agents = agents }
                self.rightPanel.agentsChanged()
            }
        case "agent_rows":
            let (threadID, agentID) = (event.string("thread_id"), event.string("agent_id"))
            guard ShownThreads.contains(threadID) else { return nil }
            let (reset, start, remove) = (event.bool("reset"), event.int("start"), event.int("remove"))
            let rows = event.objects("rows").compactMap { RowModel(json: $0, chat: false) }
            let at = TranscriptPlace(json: event["at"] as? [String: Any])
            return { [weak self] in
                guard let self, self.transcript.threadID == threadID, self.rightPanel.shownAgent == agentID else { return }
                self.agentTranscript.apply(reset: reset, start: start, remove: remove, rows: rows, earlier: false, at: at)
            }
        case "code_spans":
            let request = (event["id"] as? NSNumber)?.uint64Value ?? 0
            let lines = (event["lines"] as? [[NSNumber]] ?? []).map { $0.map(\.int32Value) }
            let file = event.int("file")
            return { [weak self] in self?.rightPanel.colour(request: request, file: file, lines: lines) }
        case "spans":
            let (threadID, rowID) = (event.string("thread_id"), event.string("row_id"))
            let spans = event["spans"] as? [NSNumber] ?? []
            return { [weak self] in
                guard let self else { return }
                if let sideChat = self.sideChat, sideChat.threadID == threadID { sideChat.transcript.apply(spans: spans, rowID: rowID) }
                guard self.transcript.threadID == threadID else { return }
                self.transcript.apply(spans: spans, rowID: rowID)
                self.agentTranscript.apply(spans: spans, rowID: rowID)
            }
        case "ui_patch":
            let (threadID, rowID) = (event.string("thread_id"), event.string("row_id"))
            guard let patched = ProgramStore.patch(rowID: rowID, ops: event.objects("ops")) else { return nil }
            let width = TranscriptColumn.width
            let tree = UiContent.prepare(patched.tree, width: width, rowID: rowID, cache: patched.cache, generation: patched.generation)
            let remake = { (row: RowModel) -> RowModel? in
                guard case .ui(let content) = row.kind else { return nil }
                let changed = UiContent(content, tree: tree, errors: patched.errors, cache: patched.cache, generation: patched.generation)
                return RowModel(row, kind: .ui(changed), width: width)
            }
            return { [weak self] in
                guard let self else { return }
                if let page = self.openPage, page.transcript.threadID == threadID { page.transcript.replace(rowID: rowID, with: remake) }
                if self.transcript.threadID == threadID { self.transcript.replace(rowID: rowID, with: remake) }
                if self.agentTranscript.threadID == threadID { self.agentTranscript.replace(rowID: rowID, with: remake) }
                if let sideChat = self.sideChat, sideChat.threadID == threadID { sideChat.transcript.replace(rowID: rowID, with: remake) }
            }
        case "page":
            return takePage(event)
        case "page_gone":
            let (botID, slug, message) = (event.string("bot_id"), event.string("slug"), event.string("message"))
            return { [weak self] in self?.pageGone(botID: botID, slug: slug, message: message) }
        case "ui_confirm":
            let confirm = ProgramConfirm(
                threadID: event.string("thread_id"), rowID: event.string("row_id"), callID: (event["call_id"] as? NSNumber)?.uint64Value ?? 0,
                command: event.string("command"))
            return { [weak self] in self?.programConfirm = confirm }
        case "live":
            let threadID = event.string("thread_id")
            let live = event.bool("live")
            return { [weak self] in
                guard let self else { return }
                if let sideChat = self.sideChat, sideChat.threadID == threadID { sideChat.transcript.setLive(live) }
                guard self.transcript.threadID == threadID else { return }
                self.transcript.setLive(live)
                self.showWhatLoaded()
                if self.agentTranscript.threadID == threadID { self.agentTranscript.setLive(live) }
            }
        case "activity":
            let threadID = event.string("thread_id")
            let activity = Activity(
                json: event.object("activity") ?? [:], waiting: event.objects("waiting"), context: event.object("context"),
                outOfReach: event.bool("out_of_reach")
            )
            return { [weak self] in
                guard let self else { return }
                if let sideChat = self.sideChat, sideChat.threadID == threadID {
                    if sideChat.activity != activity { sideChat.activity = activity }
                    sideChat.transcript.setActivity(activity)
                }
                guard self.transcript.threadID == threadID else { return }
                if self.activity != activity { self.activity = activity }
                self.transcript.setActivity(activity)
            }
        case "gateway":
            let gateway = GatewayState(json: event.object("gateway") ?? [:])
            return { [weak self] in
                guard let self, self.gateway != gateway else { return }
                self.gateway = gateway
            }
        case "sign_ins":
            let signIns = event.objects("sign_ins").map(NeededSignIn.init)
            return { [weak self] in self?.signIns = signIns }
        case "notifications":
            let settings = NotificationSettings(json: event.object("settings") ?? [:])
            return { [weak self] in
                guard let self, self.notificationSettings != settings else { return }
                self.notificationSettings = settings
            }
        case "alert":
            guard let alert = AlertEvent(json: event) else { return nil }
            return { [weak self] in self?.present(alert) }
        case "badge":
            let count = event.int("count")
            return { [weak self] in
                guard let self, self.badgeCount != count else { return }
                self.badgeCount = count
            }
        case "work":
            let work = ServerWork.list(event.objects("servers"))
            return { [weak self] in
                guard let self, self.work != work else { return }
                self.work = work
            }
        case "thread_error":
            let message = event.string("message")
            return { [weak self] in self?.errorMessage = message }
        case "open_url":
            guard let url = URL(string: event.string("url")) else { return nil }
            return { Platform.open(url) }
        case "copy":
            let text = event.string("text")
            return { Platform.copy(text) }
        default:
            return nil
        }
    }

    /// The account's preferences, which another device may have changed.
    private func apply(preferences account: JSON) {
        let shelved = workingShelf
        guard preferences.received(account), workingShelf != shelved else { return }
        setThreads(everyThread)
    }

    private func apply(_ account: Account) {
        let wasSignedIn = self.account.signedIn
        self.account = account
        if wasSignedIn && !account.signedIn {
            openEmptyDraft()
            enrollToken = nil
            usage = UsageModel()
        }
    }

    private func apply(servers all: [Server]) {
        let composerWasConnected = composerServer?.state == .connected
        let wereConnected = Set(self.servers.filter { $0.state == .connected }.map(\.id))
        let wereIncompatible = Set(self.servers.filter(\.isIncompatible).map(\.id))
        let servers = all.filter { !$0.removed }
        if self.servers != servers { self.servers = servers }
        let removed = all.filter(\.removed)
        if removedServers != removed { removedServers = removed }
        for server in servers where server.state == .connected && !wereConnected.contains(server.id) {
            linear.read(server.id)
            ricrac.read(server.id)
            NotificationCenter.default.post(name: .serverConnected, object: nil)
        }
        sendDeletions()
        if !composerWasConnected, composerServer?.state == .connected {
            readGit(fetch: true)
            readWorktreeStart(fetch: true)
        }
        let known = Set(all.map(\.id))
        everyProject.removeAll { !known.contains($0.serverID) }
        sortProjects()
        if everyThread.values.contains(where: { !known.contains($0.serverID) }) {
            setThreads(everyThread.filter { known.contains($0.value.serverID) })
        }
        // A server that is back with another version has finished updating.
        for server in servers where server.state == .connected {
            guard let update = serverUpdates[server.id], update.restarting, server.version != update.from else { continue }
            serverUpdates[server.id] = nil
        }
        showServerUpdates()
        showIncompatible(servers.filter { $0.isIncompatible && !wereIncompatible.contains($0.id) })
        toastUnreachable(servers)
        ensureDraftProject()
        // The server has arrived; the install command has done its job.
        if showsAddServer, servers.count > addServerCount {
            showsAddServer = false
        }
    }

    /// Another way or time to a server. It goes the way of `servers` with nothing else changed, whose
    /// pace what waits for a server follows: deletions to send, an outage another toast held back.
    private func apply(path: String?, roundTrip: Int?, serverID: String) {
        var all = servers + removedServers
        guard let index = all.firstIndex(where: { $0.id == serverID }) else { return }
        if roundTrips[serverID] != roundTrip { roundTrips[serverID] = roundTrip }
        all[index].path = path
        apply(servers: all)
    }

    /// Opens the sidebar's servers on one that can't connect until it or this client is updated,
    /// and looks for the client's update at once.
    private func showIncompatible(_ servers: [Server]) {
        guard !servers.isEmpty else { return }
        defaults.set(true, forKey: "sidebar.serversExpanded")
        if servers.contains(where: { $0.state == .clientOutdated }) { updater.check() }
    }

    /// Says why a server can't be reached until it is back, once for each time it goes away.
    private func toastUnreachable(_ servers: [Server]) {
        for server in servers {
            guard server.state != .connected else {
                dismissedOutages.remove(server.id)
                if toast?.serverID == server.id { toast = nil }
                continue
            }
            guard server.state != .connecting, let error = server.error, !dismissedOutages.contains(server.id) else { continue }
            if let toast, toast.serverID != server.id, toast.failed || toast.pending { continue }
            let title = switch server.state {
            case .clientOutdated: "Update the app to reach \(server.shortName)"
            case .serverOutdated: "Update \(server.shortName) to reach it"
            default: "Couldn't reach \(server.shortName)"
            }
            let unreachable = Toast(title: title, description: error, failed: true, serverID: server.id)
            if toast != unreachable { toast = unreachable }
        }
    }

    private func apply(threads new: [ThreadInfo], serverID: String) {
        var kept = everyThread.filter { $0.value.serverID != serverID }
        for thread in new { kept[thread.id] = thread }
        for (id, server) in deletions where server == serverID {
            deletedThreads[id] = kept.removeValue(forKey: id)
            if deletedThreads[id] == nil { deletions[id] = nil }
        }
        setThreads(kept)
        threadsArrived()
    }

    /// Leaves the server's threads as `apply(threads:)` would with its whole list.
    private func apply(changed: [ThreadInfo], gone: [String], serverID: String) {
        let left = gone.filter { (anyThread($0) ?? deletedThreads[$0])?.serverID ?? serverID == serverID }
        guard changed.count + left.count > Self.placedOneByOne else {
            for id in left { place(nil, id: id) }
            for thread in changed { place(thread, id: thread.id) }
            showSelectedThread()
            openSideChatThread()
            return threadsArrived()
        }
        var kept = everyThread
        for id in left {
            if deletions[id] == nil { kept[id] = nil } else { place(nil, id: id) }
        }
        for thread in changed {
            if deletions[thread.id] == nil { kept[thread.id] = thread } else { place(thread, id: thread.id) }
        }
        setThreads(kept)
        threadsArrived()
    }

    /// How many changed threads are moved in their lists; for more, sorting the lists again is faster.
    private static let placedOneByOne = 500

    private func threadsArrived() {
        openArrivedThreads()
        if case .thread(let id) = selection, anyThread(id) == nil {
            openEmptyDraft()
        }
        markOpenThreadSeen()
        restoreSelection()
    }

    private func upsert(_ thread: ThreadInfo) {
        let before = anyThread(thread.id)
        guard before != thread else { return }
        setThread(thread, id: thread.id)
        openArrivedThreads()
        markOpenThreadSeen()
        guard let before else { return }
        if !before.isArchived, thread.isArchived, before.pullRequest != thread.pullRequest { revealedThreadID = thread.id }
        guard selection == .thread(thread.id) else { return }
        if before.moving != nil, let moved = thread.moved, moved.to { goOnThere(thread, moved) }
        if before.turnEndedAt != thread.turnEndedAt || (before.running && !thread.running) { workspaceVersion += 1 }
    }

    /// A reply in the open thread, or in the side chat the panel shows, has been seen once Motile
    /// is in front.
    func markOpenThreadSeen() {
        guard Platform.isActive else { return }
        let shownSideChat = sideChat.flatMap { $0.opened && rightPanel.isOpen ? anyThread($0.threadID) : nil }
        for thread in [selectedThread, shownSideChat].compactMap(\.self) where thread.unread || thread.woke {
            core.send("mark_seen", ["thread_id": thread.id])
        }
    }

    private func removeThread(_ id: String) {
        setThread(nil, id: id)
        rightPanel.forget(id)
        lastAgents[id] = nil
        if selection == .thread(id) { openEmptyDraft() }
    }

    private func apply(projects new: [Project], serverID: String) {
        let git = gitProject?.git
        defer { if gitProject?.git != git { workspaceVersion += 1 } }
        everyProject = everyProject.filter { $0.serverID != serverID } + new
        sortProjects()
        ImageFiles.shared.warm(new.compactMap(\.iconPath))
        ensureDraftProject()
        openAwaitedProject()
        pickAwaitedFolder()
        // A server that has just started hasn't read the repository yet.
        if let project = gitProject, project.serverID == serverID, project.git == nil { readGit() }
    }

    /// Puts every project where it is listed: the account's servers' folders, their "No project",
    /// or the removed servers' projects.
    private func sortProjects() {
        let removed = Set(removedServers.map(\.id))
        let live = everyProject.filter { !removed.contains($0.serverID) }
        let updated = live.filter { !$0.noProject }.sorted { $0.createdAt < $1.createdAt }
        // Every row of the sidebar looks at the projects, so they only change when they did.
        if updated != projects { projects = updated }
        let order = servers.map(\.id)
        var none = live.filter(\.noProject)
        none.sort { (order.firstIndex(of: $0.serverID) ?? order.count) < (order.firstIndex(of: $1.serverID) ?? order.count) }
        if none != noProjects { noProjects = none }
        let gone = everyProject.filter { removed.contains($0.serverID) }
        if gone != removedProjects { removedProjects = gone }
    }

    private func indexProjects() {
        projectsByKey = Dictionary(grouping: projects + noProjects, by: \.key)
        projectsByID = Dictionary((projects + noProjects + removedProjects).map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    // MARK: Lookups

    /// The lists leave out the threads agents started, which their parents show.
    private func setThreads(_ new: [String: ThreadInfo]) {
        defer { openSideChatThread() }
        let new = new.mapValues(shelved)
        threads = new.filter { $0.value.inSidebar }
        startedThreads = new.filter { !$0.value.inSidebar }
        let listed = Array(threads.values).sorted(by: ThreadInfo.listed)
        activeThreads = listed.filter { $0.section == .active }
        workingThreads = listed.filter { $0.section == .working }
        snoozedThreads = listed.filter { $0.section == .snoozed }
        archivedThreads = listed.filter { $0.section == .archived }
        showSelectedThread()
    }

    /// Changes one thread, and moves it in its list only when its place there changed.
    private func setThread(_ thread: ThreadInfo?, id: String) {
        if let botID = botIDsByChat[id], let bot = bots[botID] {
            guard let thread else { return }
            return setBot(bot.with(chat: thread))
        }
        if let groupID = groupIDsByChat[id], let group = groups[groupID] {
            guard let thread else { return }
            return setGroup(group.with(chat: thread))
        }
        guard deletions[id] == nil else { return place(thread, id: id) }
        defer {
            showSelectedThread()
            if sideChat?.threadID == id { openSideChatThread() }
            if forkToOpen == id { openForkOnceHere() }
        }
        place(thread, id: id)
    }

    /// Puts the thread among the threads and in its list, or among the deleted ones.
    private func place(_ thread: ThreadInfo?, id: String) {
        guard deletions[id] == nil else {
            deletedThreads[id] = thread
            if thread == nil { deletions[id] = nil }
            return
        }
        let thread = thread.map(shelved)
        let before = threads[id]
        if thread?.inSidebar ?? true {
            threads[id] = thread
            if startedThreads[id] != nil { startedThreads[id] = nil }
        } else {
            startedThreads[id] = thread
            if before != nil { threads[id] = nil }
        }
        ThreadInfo.relist(from: before, to: thread, in: changeList)
    }

    /// The thread in the part of the sidebar it is listed in here: a working one among the active
    /// ones while working threads have no shelf.
    private func shelved(_ thread: ThreadInfo) -> ThreadInfo {
        guard thread.section == .working || thread.section == .active else { return thread }
        var shelved = thread
        shelved.section = workingShelf ? thread.awakeSection : .active
        return shelved
    }

    private func changeList(_ section: ThreadSection, _ change: (inout [ThreadInfo]) -> Void) {
        switch section {
        case .active: change(&activeThreads)
        case .working: change(&workingThreads)
        case .snoozed: change(&snoozedThreads)
        case .archived: change(&archivedThreads)
        case .sleeping: break
        }
    }

    /// Keeps `selectedThread` and `parentThread` as the threads have them, assigned only when they change.
    func showSelectedThread() {
        let selected: ThreadInfo? = if case .thread(let id) = selection { anyThread(id) } else { nil }
        if selectedThread != selected { selectedThread = selected }
        let bot = bot(ofChat: selected?.id)
        if selectedBot != bot { selectedBot = bot }
        let group = group(ofChat: selected?.id)
        if selectedGroup != group { selectedGroup = group }
        if let open = openPage, open.botID != bot?.id { leavePage(open) }
        if openPage == nil, let bot, let slug = leftPages.removeValue(forKey: bot.id), bot.pages.contains(where: { $0.slug == slug }) {
            openPage(slug, of: bot)
        }
        let parent = selected?.parentID.flatMap { anyThread($0) }
        if parentThread != parent { parentThread = parent }
    }

    /// Opens the thread an agent the open thread's agent started works in, or the one whose agent
    /// started it. On a phone the panel it was opened from goes away.
    func openStartedThread(_ threadID: String) {
        guard anyThread(threadID) != nil else { return }
        // The agents stay in view on the way between a thread and the agents it started, and where
        // the panel covers the thread, they are what it opens on there.
        let showsAgents = rightPanel.isOpen && rightPanel.tabs.active == .agents
        select(.thread(threadID))
        if showsAgents { rightPanel.open(.agents) }
        if Platform.panelCoversThread { rightPanel.isOpen = false }
    }

    var selectedDraft: ThreadDraft? {
        guard case .draft(let id) = selection else { return nil }
        return threadDrafts.first { $0.id == id }
    }

    /// Every draft with something written in it, newest first. The open one is listed as it was
    /// when it was opened, and one being sent at once, until its thread takes its place, unless
    /// the working shelf lists it.
    var listedDrafts: [ListedDraft] {
        threadDrafts.reversed().compactMap { draft -> ListedDraft? in
            if let sending = sendingDrafts[draft.id] {
                return workingShelf ? nil : ListedDraft(draft: draft, preview: sending.preview, sending: true)
            }
            let written = selection == .draft(draft.id) ? openedDraftPreview : draftPreviews[draft.id]
            return written.map { ListedDraft(draft: draft, preview: $0) }
        }
    }

    /// The drafts being sent, newest first, which the working shelf lists until their threads
    /// take their place.
    var startingDrafts: [ListedDraft] {
        guard workingShelf else { return [] }
        return threadDrafts.reversed().compactMap { draft in
            sendingDrafts[draft.id].map { ListedDraft(draft: draft, preview: $0.preview, sending: true) }
        }
    }

    /// The shelf the thread, or the draft that starts it, is listed on.
    func shelf(of id: String) -> ThreadSection? {
        if let thread = anyThread(id) { return thread.section == .active ? nil : thread.section }
        return startingDrafts.contains { $0.id == id } ? .working : nil
    }

    /// The first line of what was written in a draft without its marks of the files attached, or how
    /// many are. Nothing for a draft that is still empty.
    private func preview(of draft: ThreadDraft) -> String? {
        Self.preview(text: drafts[draft.id] ?? "", attachments: attachmentNames(draft.id))
    }

    private func refreshDraftPreviews() {
        let others = threadDrafts.filter { selection != .draft($0.id) }
        let previews = Dictionary(others.compactMap { draft in preview(of: draft).map { (draft.id, $0) } }, uniquingKeysWith: { first, _ in first })
        if draftPreviews != previews { draftPreviews = previews }
    }

    static func preview(text: String, attachments: [String]) -> String? {
        let text = AttachmentMarks.plain(text, files: attachments).trimmingCharacters(in: .whitespacesAndNewlines)
        if let line = text.split(separator: "\n").first { return String(line) }
        guard !attachments.isEmpty else { return nil }
        return attachments.count == 1 ? "1 attachment" : "\(attachments.count) attachments"
    }

    func isSending(_ draft: ThreadDraft) -> Bool {
        sendingDrafts[draft.id] != nil
    }

    func project(_ id: String?) -> Project? {
        id.flatMap { projectsByID[$0] }
    }

    /// The projects, the one a thread was last started in first. A project without threads
    /// counts from when it was added.
    var recentProjects: [Project] {
        var lastUsed: [String: Double] = [:]
        for thread in threads.values {
            lastUsed[thread.projectID] = max(lastUsed[thread.projectID] ?? 0, thread.createdAt)
        }
        return projects.sorted { (lastUsed[$0.id] ?? $0.createdAt, $0.id) > (lastUsed[$1.id] ?? $1.createdAt, $1.id) }
    }

    /// The projects a new thread can start in, each once however many servers have it: the one
    /// a thread was last started in first, and "No project" last.
    var pickableProjects: [Project] {
        var seen = Set<String>()
        let keys = (recentProjects + noProjects).map(\.key).filter { seen.insert($0).inserted }
        return keys.compactMap(preferredCopy(of:))
    }

    /// The project on each of the account's servers that has it, in the servers' order.
    func copies(of key: String) -> [Project] {
        guard let all = projectsByKey[key] else { return [] }
        return servers.compactMap { server in all.first { $0.serverID == server.id } }
    }

    /// The copy of the project a new thread starts in: the one its group picks when a group was
    /// picked last, the one the open thread or draft is in, then the one last picked, on a connected
    /// server before one that isn't.
    func preferredCopy(of key: String) -> Project? {
        if let group = pickedGroup(for: key), let copy = groupCopy(group, key: key, staying: composerProject?.serverID) { return copy }
        let copies = copies(of: key)
        if let here = composerProject, let copy = copies.first(where: { $0.id == here.id }) { return copy }
        let picked = preferences.string("new.server-\(key)")
        let connected = copies.filter { server($0.serverID)?.state == .connected }
        return connected.first { $0.serverID == picked } ?? connected.first ?? copies.first { $0.serverID == picked } ?? copies.first
    }

    /// The servers the open draft's project is on, when it is on more than one.
    var draftProjectCopies: [Project] {
        guard selectedThread == nil, let project = project(selectedDraft?.projectID) else { return [] }
        let copies = copies(of: project.key)
        return copies.count > 1 ? copies : []
    }

    /// The open draft's project on the next server that has it, after the last the first.

    /// What ⌘⇧N and ⌘⌥N open: the project on the server picked for it, or the next server that has
    /// it while an empty draft is open there, so that pressing again goes through the servers.
    func projectToOpen(_ key: String) -> Project? {
        let copies = copies(of: key)
        if let draft = selectedDraft, preview(of: draft) == nil, let index = copies.firstIndex(where: { $0.id == draft.projectID }) {
            return copies[(index + 1) % copies.count]
        }
        return preferredCopy(of: key)
    }

    func server(_ id: String?) -> Server? {
        servers.first { $0.id == id } ?? removedServers.first { $0.id == id }
    }

    /// The servers whose agents' spending the usage counts: the removed ones' too, from the copies.
    var usageServers: [Server] { servers + removedServers }

    /// Whether the server was removed from the account, so that nothing can be done there.
    func isRemoved(_ serverID: String?) -> Bool {
        removedServers.contains { $0.id == serverID }
    }

    /// Whether the thread is a copy of a removed server's, which can only be read.
    func onRemovedServer(_ thread: ThreadInfo) -> Bool {
        isRemoved(thread.serverID)
    }

    /// What the right panel says in place of what it can't show of a removed server.
    private func removedNote(_ serverID: String) -> String? {
        guard isRemoved(serverID) else { return nil }
        return "“\(server(serverID)?.shortName ?? "Its server")” is unlinked, so this thread is read-only."
    }

    /// The server the open thread was on, once it was removed from the account. The thread then
    /// ends with the way to go on elsewhere, in place of the composer.
    var openThreadRemovedServer: Server? {
        guard let thread = selectedThread, isRemoved(thread.serverID) else { return nil }
        return server(thread.serverID)
    }

    /// The project the composer's thread works in, or the one the open draft would start in.
    var composerProject: Project? {
        threadProject ?? project(selectedDraft?.projectID)
    }

    func composerProject(_ scope: ComposerScope) -> Project? {
        guard scope.sideChat != nil else { return composerProject }
        return composerThread(scope).flatMap { project($0.projectID) }
    }

    /// The line over the thread's title: its project, its branch, and whether it starts in a new
    /// worktree.
    var composerProjectLine: [String]? {
        let project = composerProject
        let folder = selectedThread.map { CoreBridge.pathName($0.cwd) }
        guard let name = project?.name ?? folder else { return nil }
        if draftUsesWorktree, let start = draftStart { return [name, start, "New Worktree"] }
        guard let branch = project?.branch else { return [name] }
        return [name, branch]
    }

    /// The open thread's project, as the thread works in it.
    var threadProject: Project? {
        guard let thread = selectedThread else { return nil }
        return project(thread.projectID)?.seen(from: thread)
    }

    /// The project git works in from here: the open thread's, or the open draft's, unless its
    /// thread starts in a new worktree, where only its base can be pulled.
    var gitProject: Project? {
        let project = threadProject ?? (draftUsesWorktree ? nil : project(selectedDraft?.projectID))
        guard let project, canUseGit(of: project) else { return nil }
        return project
    }

    /// The toast to draw here: a project's anywhere, a git one over the checkout git works in
    /// from here, or over the project the open draft starts a worktree in.
    var openToast: Toast? {
        guard let toast else { return nil }
        if let serverID = toast.serverID { return composerServer?.id == serverID ? toast : nil }
        guard let wanted = toast.checkoutID else { return toast }
        let draftProject = draftUsesWorktree ? project(selectedDraft?.projectID) : nil
        guard let checkoutID = (gitProject ?? draftProject)?.checkoutID, wanted == checkoutID else { return nil }
        return toast
    }

    /// The folder the right panel looks into: the one the open thread works in, or the project's
    /// for the open draft.
    var panelTarget: PanelTarget? {
        if let bot = selectedBot {
            return PanelTarget(
                key: bot.chatID, serverID: bot.serverID, projectID: BotInfo.projectID(bot.id), threadID: bot.chatID, name: bot.name, hasFolder: true,
                repository: false, worktree: false, awaitsWorktree: false, pullRequest: nil, botScreen: bot.ownScreen ? bot.id : nil)
        }
        if let group = selectedGroup {
            return PanelTarget(
                key: group.chatID, serverID: group.serverID, projectID: "", threadID: group.chatID, name: group.title, hasFolder: false,
                repository: false, worktree: false, awaitsWorktree: false, pullRequest: nil)
        }
        guard let project = threadProject ?? project(selectedDraft?.projectID) else { return nil }
        let folder = project.noProject ? selectedThread?.cwd : project.worktree?.path
        let awaitsWorktree = selectedThread == nil && draftUsesWorktree
        // A thread without a project has no folder until it starts.
        let hasFolder = !project.noProject || selectedThread != nil
        return PanelTarget(
            key: draftKey, serverID: project.serverID, projectID: project.id, threadID: selectedThread?.id,
            name: hasFolder ? CoreBridge.pathName(folder ?? project.path) : project.name, hasFolder: hasFolder,
            repository: hasFolder && project.branch != nil, worktree: project.worktree != nil, awaitsWorktree: awaitsWorktree,
            pullRequest: awaitsWorktree ? nil : (selectedThread?.pullRequest ?? project.git?.pullRequest)?.number)
    }

    /// Why no pull request can be shown here, when none can.
    var pullRequestsUnavailable: String? {
        guard let target = panelTarget, let server = server(target.serverID) else { return nil }
        if let note = removedNote(server.id) { return note }
        guard target.hasFolder else { return AppStore.noFolderYet }
        guard server.protocolVersion >= 8 else { return "Update \(server.shortName) to see pull requests here." }
        return target.repository ? nil : "This folder isn't a git repository."
    }

    /// Why the thread's pull request tab has nothing to show here, when it hasn't.
    var pullRequestUnavailable: String? {
        guard let target = panelTarget else { return nil }
        return pullRequestsUnavailable ?? (target.pullRequest == nil ? "This branch has no pull request yet." : nil)
    }

    /// Why the Actions tabs have nothing to show here, when they haven't.
    var actionsUnavailable: String? {
        guard let target = panelTarget, let server = server(target.serverID) else { return nil }
        if let reason = pullRequestsUnavailable { return reason }
        return server.protocolVersion >= 45 ? nil : "Update \(server.shortName) to see its GitHub Actions here."
    }

    /// The server lists, links, edits and watches pull requests, and reviews their lines.
    var pullRequestsExtended: Bool {
        guard let target = panelTarget, let server = server(target.serverID) else { return false }
        return server.protocolVersion >= 9
    }

    /// What the server does with pull requests by itself.
    func setPullRequestSettings(
        doneOnMerge: Bool? = nil, cleanMergedWorktrees: WorktreeCleanup? = nil, pullDefaultBranch: Bool? = nil,
        on server: Server
    ) {
        let cleanup = cleanMergedWorktrees ?? server.cleanMergedWorktrees
        let settings: JSON = [
            "done_on_merge": doneOnMerge ?? server.doneOnMerge,
            "remove_merged_worktrees": cleanup == .delete,
            "clean_merged_worktrees": cleanup.rawValue,
            "pull_default_branch": pullDefaultBranch ?? server.pullDefaultBranch,
        ]
        core.send("set_pull_request_settings", ["server_id": server.id, "settings": settings]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Opens the pull request's tab, or the pull request on GitHub where the tab can't show it.
    func showPullRequest(_ url: URL) {
        toast = nil
        guard panelUnavailable == nil, pullRequestUnavailable == nil else { return Platform.open(url) }
        rightPanel.open(.pullRequest)
    }

    /// Puts a prompt that a pull request's tab wrote in the composer, under what is there, for
    /// the user to read and send.
    func handOff(_ prompt: String) {
        let written = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = written.isEmpty ? prompt : "\(written)\n\n\(prompt)"
        if rightPanel.isMaximized { rightPanel.toggleMaximized() }
        if Platform.panelCoversThread { rightPanel.isOpen = false }
        composerFocus += 1
    }

    /// Puts the prompt in the composer of the open draft. From a thread it opens a draft in the
    /// project first, which takes the panel's open tab along.
    func startWork(_ prompt: String, in projectID: String) {
        guard selectedDraft == nil else { return handOff(prompt) }
        guard let project = project(projectID) else { return }
        let tab = rightPanel.tabs.active
        startNewThread(in: project)
        if let tab, tab.blankNumber == nil { rightPanel.open(tab) }
        handOff(prompt)
    }

    /// The open thread's server can show its screen, in the panel's Screen tab.
    var showsScreen: Bool {
        guard let target = panelTarget else { return false }
        return server(target.serverID)?.screen != nil
    }

    /// Opens the thread's server's screen in the panel, on iOS zoomed in on the dialog.
    func openScreen(on dialog: ScreenDialog, of thread: ThreadInfo) {
        screen.focus[thread.serverID] = ScreenFocus(area: dialog.area)
        rightPanel.open(.screen)
    }

    /// Opens the thread's server's screen, on the dialog that is open there if there is one.
    func openScreen(of threadID: String) {
        guard let thread = anyThread(threadID), let dialog = thread.dialogs.first else { return rightPanel.open(.screen) }
        openScreen(on: dialog, of: thread)
    }

    /// The dialogs open on the screen aren't the thread's: it stops showing and waiting on them.
    func dismissDialogs(of thread: ThreadInfo) {
        for dialog in thread.dialogs {
            guard let now = anyThread(thread.id) else { return }
            update(now, ["dismissed_dialog": dialog.id]) { $0.dialogs.removeAll { $0.id == dialog.id } }
        }
    }

    /// Clears the thread's goal, asking first, or puts away one that ended.
    func clearGoal(of thread: ThreadInfo) {
        guard let consequence = thread.goal?.consequence else { return clearGoalNow(threadID: thread.id) }
        clearingGoal = ClearGoalQuestion(threadID: thread.id, consequence: consequence)
    }

    /// Stops the agent too, while it works towards the goal.
    func clearGoalNow(threadID: String) {
        guard let thread = anyThread(threadID) else { return }
        update(thread, ["clear_goal": true]) { $0.goal = nil }
    }

    /// Takes back the move that waits for the thread's turn to end.
    func keepHere(_ thread: ThreadInfo) {
        update(thread, ["keep_here": true]) { $0.moving = nil }
    }

    /// Opens the thread that moved while it was open on the server it moved to, with what was written
    /// and attached in the meantime.
    private func goOnThere(_ thread: ThreadInfo, _ moved: MovedThread) {
        takeLatest(thread.id)
        if let text = draftTexts.text(for: thread.id), !text.isEmpty {
            setText(text, for: moved.threadID)
            setText("", for: thread.id)
        }
        if let attached = attachmentsByKey.removeValue(forKey: thread.id) {
            attachmentsByKey[moved.threadID] = attached
            upload(attached, to: moved.serverID)
        }
        openThread(serverId: moved.serverID, threadId: moved.threadID)
    }

    /// Shows the open thread's server's screen above the other apps: in a window of its own on the
    /// Mac, in the system's picture in picture on iOS. On the Mac it leaves the place it was in.
    func popOutScreen(from place: ScreenPlace) {
        guard let target = panelTarget else { return }
        #if os(macOS)
        ScreenWindows.open(target.screenID, store: self)
        switch place {
        case .tab: rightPanel.removeScreen()
        case .float: screen.closeFloat(target.key)
        case .window, .fullScreen: break
        }
        #else
        ScreenPictureInPicture.shared.start(target.screenID, store: self)
        #endif
    }

    /// The folder a chat's file or change is in: the bot's home, or a group chat member's.
    func detailTarget(_ detail: PanelDetail) -> PanelTarget? {
        guard let group = selectedGroup else { return panelTarget }
        guard let botID = detail.botID, let bot = bot(botID) else { return nil }
        return PanelTarget(
            key: "\(group.chatID)/\(bot.id)", serverID: group.serverID, projectID: BotInfo.projectID(bot.id), threadID: nil, name: bot.name,
            hasFolder: true, repository: false, worktree: false, awaitsWorktree: false, pullRequest: nil)
    }

    /// Why the right panel has nothing to show here, when it hasn't.
    var panelUnavailable: String? {
        guard let target = panelTarget else { return "Add a project to see its files." }
        if let note = removedNote(target.serverID) { return note }
        guard let server = server(target.serverID), server.state == .connected else { return "Your server isn't connected." }
        return server.protocolVersion >= 7 ? nil : "Update \(server.shortName) to see files and changes."
    }

    static let noFolderYet = "A thread without a project gets its folder once you send its first message."

    /// Why the files and the changes can't be shown here, when they can't.
    var folderUnavailable: String? {
        if let reason = panelUnavailable { return reason }
        return panelTarget?.hasFolder == false ? AppStore.noFolderYet : nil
    }

    /// Why no terminal can be opened here, when none can.
    var terminalUnavailable: String? {
        guard let target = panelTarget, let server = server(target.serverID) else { return nil }
        guard server.state == .connected else { return "Your server isn't connected." }
        guard target.threadID == nil else { return nil }
        guard server.protocolVersion >= 48 else { return "Update \(server.shortName) to open a terminal before the thread starts." }
        return target.awaitsWorktree ? "Available once the thread's worktree is made." : nil
    }

    /// The server the composer is talking to: the open thread's, or the open draft's project's.
    var composerServer: Server? { composerServer(.main) }

    func composerServer(_ scope: ComposerScope) -> Server? {
        if let thread = composerThread(scope) { return server(thread.serverID) }
        return selectedDraft.flatMap(server(of:)) ?? servers.first
    }

    /// The server a draft starts its thread on: its project's, or the first one.
    private func server(of draft: ThreadDraft) -> Server? {
        server(project(draft.projectID)?.serverID) ?? servers.first
    }

    /// The models the composer offers. An open thread on a server from before accounts stays
    /// with its agent.
    var composerModels: [ModelInfo] { composerModels(.main) }

    func composerModels(_ scope: ComposerScope) -> [ModelInfo] {
        let server = composerServer(scope)
        let models = server?.models ?? []
        guard let thread = composerThread(scope), server?.switchesAccounts != true else { return models }
        return models.filter { $0.agent == thread.agent }
    }

    /// The model the thread runs, or the one the draft starts with: the first one offered when its
    /// own isn't.
    var composerModel: ModelInfo? { composerModel(.main) }

    func composerModel(_ scope: ComposerScope) -> ModelInfo? {
        if let thread = composerThread(scope) {
            let next = thread.next
            return composerServer(scope)?.running(next.model, account: next.account, of: next.agent, effort: next.effort)
        }
        return Server.model(composerDraft(scope)?.model, account: composerAccountID(scope), among: composerModels(scope))
    }

    /// The account the composer's thread or draft works with, by id.
    private func composerAccountID(_ scope: ComposerScope) -> String? {
        composerThread(scope).map { $0.next.account } ?? composerDraft(scope)?.agentAccount
    }

    /// The agent a draft starts with: its model's, or its server's first model's.
    func agent(of draft: ThreadDraft) -> Agent? {
        guard let server = server(of: draft) else { return nil }
        return Server.model(draft.model, account: draft.agentAccount, among: server.models)?.agent
    }

    /// The accounts the composer offers the models of, each agent's that a new thread
    /// would start on first.
    var composerAccounts: [AgentAccount] { composerAccounts(.main) }

    func composerAccounts(_ scope: ComposerScope) -> [AgentAccount] {
        let server = composerServer(scope)
        let agents = Set(composerModels(scope).map(\.agent))
        let order = server?.accountsByRoom ?? []
        let place = { (account: AgentAccount) in order.firstIndex(of: account.id) ?? order.count }
        return Agent.allCases.filter(agents.contains).flatMap { agent in
            (server?.accounts(of: agent) ?? []).enumerated()
                .sorted { (place($0.element), $0.offset) < (place($1.element), $1.offset) }
                .map(\.element)
        }
    }

    /// The account of the composer's model's agent the thread works with.
    var composerAccount: AgentAccount? { composerAccount(.main) }

    func composerAccount(_ scope: ComposerScope) -> AgentAccount? {
        guard let model = composerModel(scope) else { return nil }
        return composerServer(scope)?.account(composerAccountID(scope), of: model.agent)
    }

    /// The model the composer shows, with the account when its agent has more than one.
    var composerModelLabel: String { composerModelLabel(.main) }

    func composerModelLabel(_ scope: ComposerScope) -> String {
        guard let model = composerModel(scope) else { return "No provider" }
        return composerServer(scope)?.label(of: model, account: composerAccountID(scope)) ?? model.shortName
    }

    /// The composer's model runs through the gateway.
    func composerProxied(_ scope: ComposerScope) -> Bool {
        guard let model = composerModel(scope) else { return false }
        return composerServer(scope)?.runsThroughGateway(composerAccountID(scope), of: model.agent) ?? false
    }

    /// The composer's model runs on one of the gateway's accounts it is pinned to.
    func composerPinned(_ scope: ComposerScope) -> Bool {
        guard let model = composerModel(scope) else { return false }
        return composerServer(scope)?.runsPinned(composerAccountID(scope), of: model.agent) ?? false
    }

    /// The model the thread's last turn ran, with the account when its agent has more than one.
    func modelLabel(of thread: ThreadInfo) -> String {
        let ran = thread.ran
        return modelLabel(ran.model, account: ran.account, of: ran.agent, on: thread.serverID)
    }

    func modelLabel(_ model: String?, account: String, of agent: Agent, on serverID: String) -> String {
        guard let server = server(serverID) else { return model ?? agent.name }
        guard let running = server.running(model, account: account, of: agent, effort: nil) else {
            return server.name(ofModel: model, agent: agent)
        }
        return server.label(of: running, account: account)
    }

    /// The effort a model runs at, the model's own when it is given none, where the model takes one;
    /// the one it was given while the server's models are not known.
    func effort(_ effort: String?, of model: String?, account: String, of agent: Agent, on serverID: String) -> String? {
        guard let running = server(serverID)?.running(model, account: account, of: agent, effort: effort) else {
            return effort.flatMap { $0.isEmpty ? nil : $0 }
        }
        return running.efforts.isEmpty ? nil : BotSettingsDraft.effort(effort ?? "", of: running)
    }

    /// What the composer's model menu lists: each account with its agent's models, titled with
    /// its agent's name, and named when its agent has more than one.
    /// The Gateway account goes unnamed, as the gateway's symbol follows its title.
    func composerChoices(_ scope: ComposerScope) -> [ModelChoices] {
        let (server, models) = (composerServer(scope), composerModels(scope))
        return composerAccounts(scope).flatMap { account in
            ModelChoices.of(account, amongSeveral: (server?.accounts(of: account.agent).count ?? 0) > 1, offering: models)
        }
    }

    /// The effort the thread or the draft runs at: "" where the agent applies its own default.
    var composerEffort: String? { composerEffort(.main) }

    func composerEffort(_ scope: ComposerScope) -> String? {
        let effort = composerThread(scope).map { $0.next.effort } ?? composerDraft(scope)?.effort
        guard let model = composerModel(scope), !model.efforts.isEmpty else { return nil }
        if let effort, model.efforts.contains(effort) { return effort }
        return model.defaultEffort ?? ""
    }

    var composerAccess: Access { composerAccess(.main) }

    func composerAccess(_ scope: ComposerScope) -> Access {
        composerThread(scope)?.access ?? composerDraft(scope)?.access ?? .full
    }

    /// How much of its context window the thread's agent session takes, once it has one.
    func composerContextFill(_ scope: ComposerScope) -> ContextFill {
        (composerThread(scope) == nil ? nil : composerActivity(scope).context) ?? .empty
    }

    /// The context window the thread or the draft runs with, when its model offers more than one.
    var composerContext: ModelContext? { composerContext(.main) }

    func composerContext(_ scope: ComposerScope) -> ModelContext? {
        composerModel(scope)?.context(composerThread(scope).map { $0.next.model } ?? composerDraft(scope)?.model)
    }

    /// What the composer's text and attachments are kept under: the open draft or thread.
    var draftKey: String {
        switch selection {
        case .draft(let id), .thread(let id): return id
        }
    }

    /// What the composer says: the draft, or while the agent asks questions, the answer written to
    /// the one that shows.
    var draft: String {
        get {
            guard let asking else { return drafts[draftKey] ?? "" }
            return typedAnswer(asking)
        }
        set {
            guard let asking else { return setText(newValue, for: draftKey) }
            writeAnswer(newValue, to: asking)
        }
    }

    var attachments: [Attachment] { attachmentsByKey[draftKey] ?? [] }

    func setText(_ text: String, for key: String) {
        if drafts[key] ?? "" != text { typedSinceUndo = true }
        drafts[key] = text.isEmpty ? nil : text
        if text.isEmpty { dropEmptyFollowUps() }
        draftTexts.keep(text, for: key)
        if selection != .draft(key), threadDrafts.contains(where: { $0.id == key }) { refreshDraftPreviews() }
    }

    /// Takes what another window's store last kept under the key, before this window shows it.
    func takeLatest(_ key: String) {
        let text = draftTexts.text(for: key)
        let index = threadDrafts.firstIndex { $0.id == key }
        if text == nil, index != nil, sendingDrafts[key] == nil {
            // Discarded in another window, it is still listed in this one with what was written.
            draftTexts.keep(drafts[key] ?? "", for: key)
        } else if drafts[key] != text {
            drafts[key] = text
            dropEmptyFollowUps()
        }
        guard let index else { return }
        rightPanel.takeLatest(key)
        guard let saved = savedThreadDrafts().first(where: { $0.id == key }) else { return saveThreadDrafts() }
        guard saved != threadDrafts[index] else { return }
        threadDrafts[index] = saved
        knownDrafts[key] = saved
    }

    func holdsMessage(_ key: String) -> Bool {
        !(drafts[key] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || attachmentsByKey[key] != nil
    }

    private func keepFollowUp(_ key: String) {
        if holdsMessage(key) { followUps.insert(key) }
    }

    private func dropEmptyFollowUps() {
        guard !followUps.isEmpty else { return }
        followUps = followUps.filter(holdsMessage)
    }

    // MARK: Preferences

    private func keepSelection() {
        if isPrimary { defaults.set(keptSelection, forKey: "selection") }
        selectionKept?()
    }

    private func loadPreferences(restoring: String?) {
        if isPrimary { draftTexts.takeFormer() }
        drafts = draftTexts.all
        lastSelection = isPrimary ? defaults.string(forKey: "selection") : restoring
        // Drafts whose first message the core still sends are kept until it says which.
        threadDrafts = savedThreadDrafts()
        knownDrafts = Dictionary(threadDrafts.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        if isPrimary { takeBackLegacySendingDrafts() }
        if let restoring { windows.reopening.remove(restoring) }
        let restored = threadDrafts.first { $0.id == lastSelection && (preview(of: $0) != nil || !shownElsewhere($0.id)) }
        let restoredPreview = defaults.string(forKey: "openedDraftPreview")
        let opened = restored ?? emptyDraft()
        if opened.model == nil, opened.agentAccount == nil, opened.effort == nil { draftAwaitingServer = opened.id }
        selection = .draft(opened.id)
        if threadDrafts.contains(where: { $0.id == lastSelection }) { lastSelection = nil }
        openedDraftPreview = restored == nil ? nil : restoredPreview
        showSendingMessage()
        deletions = defaults.dictionary(forKey: "deletions") as? [String: String] ?? [:]
        botDeletions = defaults.dictionary(forKey: "botDeletions") as? [String: String] ?? [:]
        groupDeletions = defaults.dictionary(forKey: "groupDeletions") as? [String: String] ?? [:]
        resumeDeletionOffer()
    }

    /// Keeps the drafts without those that are gone, beside those of the other windows' stores.
    private func saveThreadDrafts(without gone: Set<String> = []) {
        let saved = savedThreadDrafts()
        let own = threadDrafts.map { draft in
            knownDrafts[draft.id] == draft ? saved.first { $0.id == draft.id } ?? draft : draft
        }
        let others = saved.filter { draft in !gone.contains(draft.id) && !own.contains { $0.id == draft.id } }
        threadDrafts.forEach { knownDrafts[$0.id] = $0 }
        save(others + own)
    }

    private func save(_ drafts: [ThreadDraft]) {
        defaults.set(try? JSONEncoder().encode(drafts), forKey: "threadDrafts")
    }

    /// Whether the draft goes once it isn't open. One that only has a terminal open keeps it, for
    /// the next new thread to take up.
    private func isLeftEmpty(_ draft: ThreadDraft) -> Bool {
        preview(of: draft) == nil && !isSending(draft) && rightPanel.terminals(of: draft.id).isEmpty
    }

    /// Whether another window shows the draft.
    private func shownElsewhere(_ id: String) -> Bool {
        windows.open.allObjects.contains { $0 !== self && $0.selection == .draft(id) }
    }

    /// Whether a draft with nothing in it here is another window's: it shows it, will once it opens
    /// again, or has something in it.
    private func usedElsewhere(_ draft: ThreadDraft) -> Bool {
        shownElsewhere(draft.id) || windows.reopening.contains(draft.id)
            || Self.preview(text: draftTexts.text(for: draft.id) ?? "", attachments: []) != nil
            || windows.open.allObjects.contains { $0 !== self && ($0.preview(of: draft) != nil || $0.isSending(draft)) }
    }

    private func savedThreadDrafts() -> [ThreadDraft] {
        defaults.data(forKey: "threadDrafts").flatMap { try? JSONDecoder().decode([ThreadDraft].self, from: $0) } ?? []
    }

    /// The first messages an earlier client kept itself, which the core doesn't have: they go back
    /// to their drafts, to be sent again.
    private func takeBackLegacySendingDrafts() {
        struct Legacy: Decodable {
            let text: String
        }
        guard let data = defaults.data(forKey: "sendingDrafts") else { return }
        defaults.removeObject(forKey: "sendingDrafts")
        let legacy = (try? JSONDecoder().decode([String: Legacy].self, from: data)) ?? [:]
        for (draftID, sending) in legacy where threadDrafts.contains(where: { $0.id == draftID }) {
            let written = (drafts[draftID] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            setText(written.isEmpty ? sending.text : "\(sending.text)\n\n\(written)", for: draftID)
        }
    }

    /// Forgets the drafts left with nothing in them, once the outbox has said which are on their way.
    private func dropEmptyDrafts() {
        let empty = threadDrafts.filter { selection != .draft($0.id) && isLeftEmpty($0) }
        guard !empty.isEmpty else { return }
        threadDrafts.removeAll(where: empty.contains)
        saveThreadDrafts(without: Set(empty.filter { !usedElsewhere($0) }.map(\.id)))
    }

    /// A draft that starts with what the last one was set to.
    private func addDraft() -> ThreadDraft {
        var draft = ThreadDraft()
        draft.projectID = preferences.string("new.project")
        draft.projectID = groupPlacement(of: draft.projectID, staying: false) ?? draft.projectID
        applyLastSettings(to: &draft)
        threadDrafts.append(draft)
        saveThreadDrafts()
        return draft
    }

    /// The model, account and effort are the server's, so each server keeps what was last
    /// chosen on it. A draft whose server isn't known yet keeps what it had.
    private func applyLastSettings(to draft: inout ThreadDraft) {
        draft.access = Access(rawValue: preferences.string("new.access") ?? "") ?? .full
        draft.worktree = preferences.bool("new.worktree", or: false)
        draft.base = nil
        guard let server = server(of: draft) else {
            draftAwaitingServer = draft.id
            return
        }
        if draftAwaitingServer == draft.id { draftAwaitingServer = nil }
        draft.model = preferences.string("new.model-\(server.id)")
        draft.agentAccount = preferences.string("new.agentAccount-\(server.id)")
        draft.effort = preferences.string("new.effort-\(server.id)")
        moveToRoomierAccount(&draft, on: server)
    }

    /// Starts the draft on the account of its agent that has used the least of its limits and
    /// runs its model, where the settings say so.
    private func moveToRoomierAccount(_ draft: inout ThreadDraft, on server: Server) {
        guard server.picksAccountForNewThreads, let roomier = server.roomier(than: draft.agentAccount, model: draft.model) else { return }
        draft.agentAccount = roomier.account
        if !(server.models.first { $0.id == roomier.model }?.named(draft.model) ?? false) { draft.model = roomier.model }
    }

    /// Has the next draft start with what was just chosen, and only that.
    private func rememberChoices(of draft: ThreadDraft, changedFrom before: ThreadDraft) {
        if draft.projectID != before.projectID, let project = project(draft.projectID) {
            preferences.set("new.project", project.id)
            preferences.set("new.server-\(project.key)", project.serverID)
        }
        if draft.worktree != before.worktree { preferences.set("new.worktree", draft.worktree == true) }
        if draft.access != before.access { preferences.set("new.access", draft.access.rawValue) }
        guard let server = server(of: draft) else { return }
        if draft.model != before.model { preferences.set("new.model-\(server.id)", draft.model) }
        if draft.agentAccount != before.agentAccount { preferences.set("new.agentAccount-\(server.id)", draft.agentAccount) }
        if draft.effort != before.effort { preferences.set("new.effort-\(server.id)", draft.effort) }
    }

    /// A draft with nothing in it: the one that is already there, or a new one, like the one there
    /// where that is another window's.
    private func emptyDraft() -> ThreadDraft {
        let empty = threadDrafts.filter { preview(of: $0) == nil && !isSending($0) }
        var free = empty.last { !usedElsewhere($0) }?.id
        if free == nil, var another = empty.last {
            another.id = UUID().uuidString
            threadDrafts.append(another)
            free = another.id
        }
        if let index = threadDrafts.lastIndex(where: { $0.id == free }) {
            var empty = threadDrafts[index]
            empty.from = nil
            empty.projectID = groupPlacement(of: empty.projectID, staying: true) ?? empty.projectID
            applyLastSettings(to: &empty)
            threadDrafts[index] = empty
            saveThreadDrafts()
            return empty
        }
        return addDraft()
    }

    /// Changes the open draft, and has the next draft start with what changed.
    private func updateDraft(_ change: (inout ThreadDraft) -> Void) {
        guard let index = threadDrafts.firstIndex(where: { selection == .draft($0.id) }) else { return }
        let before = threadDrafts[index]
        change(&threadDrafts[index])
        rememberChoices(of: threadDrafts[index], changedFrom: before)
        saveThreadDrafts()
    }

    private func removeDraft(_ id: String) {
        guard let draft = threadDrafts.first(where: { $0.id == id }) else { return }
        threadDrafts.removeAll { $0.id == id }
        guard !usedElsewhere(draft) else { return }
        saveThreadDrafts(without: [id])
        forget(draft)
    }

    /// Closes what a draft that is gone had open, and forgets what was written in it.
    private func forget(_ draft: ThreadDraft) {
        guard !shownElsewhere(draft.id) else { return }
        if let serverID = project(draft.projectID)?.serverID {
            terminals.closeAll(of: draft.id, on: serverID)
        }
        rightPanel.forget(draft.id)
        attachmentsByKey[draft.id] = nil
        setText("", for: draft.id)
    }

    /// Keeps the open draft pointing at a project of the account's servers, once the projects are
    /// known.
    private func ensureDraftProject() {
        defer { applyLastSettingsOnceServerKnown() }
        guard ready, let draft = selectedDraft, !startsThreads(in: project(draft.projectID)), let first = projects.first ?? noProjects.first else {
            return
        }
        moveDraft(to: first.id)
    }

    /// Gives the draft opened at launch without choices of its own its server's last ones, once
    /// the cache has said which server that is.
    private func applyLastSettingsOnceServerKnown() {
        guard let index = threadDrafts.firstIndex(where: { $0.id == draftAwaitingServer && selection == .draft($0.id) }) else { return }
        let draft = threadDrafts[index]
        guard draft.projectID == nil ? !servers.isEmpty : project(draft.projectID) != nil else { return }
        applyLastSettings(to: &threadDrafts[index])
        saveThreadDrafts()
    }

    /// Puts the open draft in a project. On another server, it keeps its model when that server
    /// runs it too, and starts with that server's last choices when it doesn't.
    private func moveDraft(to projectID: String?) {
        let from = selectedDraft.flatMap(server(of:))
        updateDraft { draft in
            draft.projectID = projectID
            draft.base = nil
        }
        guard let index = threadDrafts.firstIndex(where: { selection == .draft($0.id) }), server(of: threadDrafts[index])?.id != from?.id else { return }
        if !keepChoices(of: &threadDrafts[index], from: from) { applyLastSettings(to: &threadDrafts[index]) }
        saveThreadDrafts()
        refreshComposerModels()
    }

    /// Keeps the model, account and effort of a draft that moved from `old` to another server
    /// that runs its model, and has that server's next draft start with them.
    private func keepChoices(of draft: inout ThreadDraft, from old: Server?) -> Bool {
        guard let old, draftAwaitingServer != draft.id, let server = server(of: draft),
              let kept = server.keeps(model: draft.model, account: draft.agentAccount, from: old,
                                      remembered: preferences.string("new.agentAccount-\(server.id)")) else { return false }
        draft.model = kept.model
        draft.agentAccount = kept.account
        preferences.set("new.model-\(server.id)", draft.model)
        preferences.set("new.agentAccount-\(server.id)", draft.agentAccount)
        preferences.set("new.effort-\(server.id)", draft.effort)
        moveToRoomierAccount(&draft, on: server)
        return true
    }

    /// Has the open draft's server ask its agents what models they run, so that its menus offer
    /// what the thread would start with.
    private func refreshComposerModels() {
        guard let server = composerServer, server.state == .connected, server.refreshesModels else { return }
        core.send("request", ["server_id": server.id, "request": ["type": "refresh_models"]])
    }

    /// Opens the thread that was open when the client was last closed, once it is known.
    func restoreSelection() {
        guard let wanted = lastSelection, let thread = anyThread(wanted) else { return }
        lastSelection = nil
        guard !selectionAsked else { return openThread(serverId: thread.serverID, threadId: wanted) }
        guard let draft = selectedDraft, preview(of: draft) == nil, !isSending(draft) else { return }
        select(.thread(wanted))
    }

    // MARK: Account

    func signIn() {
        guard !signingIn else { return }
        signingIn = true
        signInError = nil
        core.send("begin_sign_in") { [weak self] result in
            guard let self else { return }
            guard case .success(let value) = result, let url = URL(string: value.string("url")) else {
                self.signInFailed("The sign-in couldn't be started.")
                return
            }
            let session = SignInSession()
            self.signInSession = session
            session.start(url: url) { [weak self] callback in
                guard let self else { return }
                self.signInSession = nil
                guard let callback else {
                    self.signingIn = false
                    return
                }
                self.core.send("complete_sign_in", ["url": callback.absoluteString]) { [weak self] result in
                    if case .failure(let error) = result { self?.signInFailed(error.message) } else { self?.signingIn = false }
                }
            }
        }
    }

    /// Signs in on an auth server that allows it without Google. Used by the demo and local work.
    func devSignIn(email: String, done: (() -> Void)? = nil) {
        signingIn = true
        core.send("dev_sign_in", ["email": email]) { [weak self] result in
            if case .failure(let error) = result { self?.signInFailed(error.message) } else { self?.signingIn = false }
            done?()
        }
    }

    private func signInFailed(_ message: String) {
        signingIn = false
        signInError = message
    }

    func signOut() {
        closeSettings()
        undo = nil
        deletions = [:]
        deletedThreads = [:]
        botDeletions = [:]
        groupDeletions = [:]
        deletedBots = [:]
        deletedGroups = [:]
        saveDeletionOffer()
        drafts = [:]
        attachmentsByKey = [:]
        memories = [:]
        let gone = Set(threadDrafts.map(\.id))
        threadDrafts = []
        saveThreadDrafts(without: gone)
        draftTexts.clear()
        closePage()
        leftPages = [:]
        openEmptyDraft()
        core.send("sign_out")
    }

    // MARK: Servers

    @ObservationIgnored private var addServerCount = 0

    /// Asks for an install command and keeps looking for the server it will link.
    func prepareToAddServer() {
        addServerCount = servers.count
        core.send("watch_servers", ["on": true])
        if let token = enrollToken, !token.isExpired(at: Date()) { return }
        regenerateEnrollToken()
    }

    func regenerateEnrollToken() {
        guard !enrollTokenPending else { return }
        enrollTokenPending = true
        core.send("create_enroll_token") { [weak self] result in
            self?.enrollTokenPending = false
            switch result {
            case .success(let value): self?.enrollToken = EnrollToken(json: value)
            case .failure(let error): self?.alert(error)
            }
        }
    }

    func stopAddingServer() {
        core.send("watch_servers", ["on": false])
        // A token links one server; the next server gets a new one.
        if servers.count != addServerCount { enrollToken = nil }
    }

    /// Whether the server runs an older version than the newest release, or one this client
    /// can't read.
    func isOutdated(_ server: Server) -> Bool {
        server.state == .serverOutdated || server.state == .connected && Version.isOlder(server.version, than: updater.latest)
    }

    /// Tells the servers that update themselves of the newest release, so they install it now.
    private func tellServersOfRelease() {
        guard let latest = updater.latest else { return }
        core.send("release_found", ["version": latest])
    }

    /// Opens the sidebar's servers on an update one of them needs: once for each release, or
    /// whenever the user looked for one.
    private func showServerUpdates(asked: Bool = false) {
        guard let latest = updater.latest, servers.contains(where: isOutdated) else { return }
        guard asked || defaults.string(forKey: "sidebar.serversOpenedFor") != latest else { return }
        defaults.set(latest, forKey: "sidebar.serversOpenedFor")
        defaults.set(true, forKey: "sidebar.serversExpanded")
    }

    /// Whether an agent works on the server: in a turn, or watching something it left running.
    func isBusy(_ server: Server) -> Bool {
        let busy = { (thread: ThreadInfo) in thread.serverID == server.id && thread.busy }
        return threads.values.contains(where: busy) || startedThreads.values.contains(where: busy)
    }

    /// Whether the server can wait for its agents before it restarts, or stop them and go on with
    /// them after.
    func canChooseRestart(_ server: Server) -> Bool {
        server.protocolVersion >= 14
    }

    /// What the server's dropdown shows: its machine, or the rows with nothing in them while it
    /// loads or once it can't.
    func stats(of serverID: String) -> ServerStats? {
        switch serverStats[serverID] ?? .loading {
        case .shown(let stats): stats
        case .loading: statsPlaceholders?.loading
        case .unknown: statsPlaceholders?.unknown
        }
    }

    /// Opens the sheet of what a chip names on iOS: a server's of what its machine does, a model's
    /// as `serverID`, the thread's server, runs it, or a member's bot's. A server the client doesn't know opens nothing.
    func showSheet(of mention: ChipMention, serverID: String) {
        switch mention {
        case .model(let model): mentionedModel = MentionedModel(mention: model, serverID: serverID)
        case .server(let server) where server.group: chipServerGroupID = serverGroups.first { $0.id == server.id }?.id
        case .server(let server): statsServerID = self.server(server.id)?.id
        case .member(let member): chipBotID = bot(member.botID)?.id
        }
    }

    /// Follows what the server's machine does while its dropdown is open. One opened again shows
    /// what it last showed until the server answers.
    func watchStats(of serverID: String, _ on: Bool) {
        if on {
            watchedStats.insert(serverID)
            if case .shown = serverStats[serverID] {} else { serverStats[serverID] = .loading }
        } else {
            watchedStats.remove(serverID)
        }
        core.send("watch_server_stats", ["server_id": serverID, "on": on])
    }

    /// Has the server install the newest release and start it: `when` its agents work, once they
    /// have finished or at once. A server that can't choose refuses while they work.
    /// Whether the server is out of reach on an older version, which another server of the account
    /// can keep an update for until it is back.
    func canQueueUpdate(_ server: Server) -> Bool {
        guard server.state == .off || server.state == .disconnected, !server.removed, server.known else { return false }
        guard server.protocolVersion >= Server.queuedUpdatesProtocol, Version.isOlder(server.version, than: updater.latest) else { return false }
        return servers.contains { $0.id != server.id && $0.state == .connected && $0.protocolVersion >= Server.queuedUpdatesProtocol }
    }

    /// Whether the other servers keep an update for the server, which is out of reach.
    func hasQueuedUpdate(_ server: Server) -> Bool {
        server.state != .connected && server.queuedUpdate != nil
    }

    /// Has the other servers update the server to the latest release once it is back.
    func queueUpdate(_ server: Server) {
        guard let version = updater.latest else { return }
        core.send("queue_update", ["server_id": server.id, "version": version]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func cancelQueuedUpdate(_ server: Server) {
        core.send("cancel_queued_update", ["server_id": server.id]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func update(_ server: Server, when: RestartWhen = .idle) {
        let current = serverUpdate(of: server)
        if current?.waiting == true, when == .now {
            return restartNow(server)
        }
        guard current == nil else { return }
        serverUpdates[server.id] = ServerUpdate(from: server.version)
        var command: JSON = ["server_id": server.id]
        if canChooseRestart(server) { command["when"] = when.rawValue }
        core.send("update_server", command) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success:
                self.serverUpdates[server.id]?.waiting = false
                self.serverUpdates[server.id]?.restarting = true
                // If the server never says it is back, the row stops waiting for it.
                DispatchQueue.main.asyncAfter(deadline: .now() + 60) { [weak self] in
                    if self?.serverUpdates[server.id]?.restarting == true { self?.serverUpdates[server.id] = nil }
                }
            case .failure(let error):
                self.updateFailed(server, error)
            }
        }
    }

    /// Has the server update the agent's CLI, or install it when it isn't installed. Its row
    /// follows the update the server says it runs.
    func updateAgent(_ agent: Agent, on server: Server) {
        core.send("update_agent", ["server_id": server.id, "agent": agent.rawValue]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Shows why the update failed, or the command that installs it when the server can't.
    func updateFailed(_ server: Server, _ error: CoreBridge.CoreError) {
        serverUpdates[server.id] = nil
        guard let install = error.install else { return alert(error) }
        updatingByHand = UpdateByHand(serverID: server.id, message: error.message, install: install)
    }

    /// The update a server is putting in place: as it says, or, from a server too old to say, as
    /// the request that began it goes.
    func serverUpdate(of server: Server) -> ServerUpdate? {
        server.update ?? serverUpdates[server.id]
    }

    /// Has a server that waits for its agents to update stop them and restart now. The request
    /// that started the update answers once it restarts.
    private func restartNow(_ server: Server) {
        core.send("update_server", ["server_id": server.id, "when": RestartWhen.now.rawValue]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setContinueSettings(afterLimits: Bool, afterRestarts: Bool, on server: Server) {
        let settings: JSON = ["after_limits": afterLimits, "after_restarts": afterRestarts]
        core.send("set_continue_settings", ["server_id": server.id, "settings": settings]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setAccountSwitching(newThreads: Bool, atLimits: Bool, on server: Server) {
        let settings: JSON = ["new_threads": newThreads, "at_limits": atLimits]
        core.send("set_account_switching", ["server_id": server.id, "settings": settings]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setSometimesOff(_ sometimesOff: Bool, on server: Server) {
        core.send("set_sometimes_off", ["server_id": server.id, "sometimes_off": sometimesOff]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Shows the server with `icon` on every device of the account; its machine's goes back to
    /// following what the machine says.
    func setIcon(_ icon: ServerIcon, on server: Server) {
        core.send("set_server_icon", ["server_id": server.id, "icon": icon.rawValue]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setAutoUpdate(_ enabled: Bool, on server: Server) {
        core.send("set_auto_update", ["server_id": server.id, "enabled": enabled]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setComputerUse(_ enabled: Bool, on server: Server) {
        core.send("set_computer_use", ["server_id": server.id, "enabled": enabled]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setAnswerDialogs(_ enabled: Bool, on server: Server) {
        core.send("set_answer_dialogs", ["server_id": server.id, "enabled": enabled]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setAutoApprove(_ enabled: Bool, on server: Server) {
        core.send("set_auto_approve", ["server_id": server.id, "enabled": enabled]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Has the server open the page of System Settings that `opens` names, for whoever is at it.
    func openPrivacySettings(_ opens: OpenSettings, on server: Server) {
        core.send("open_privacy_settings", ["server_id": server.id, "pane": opens.pane]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func setAllServers(_ settings: AllServers) {
        let json: JSON = [
            "continue_after_limits": settings.continueAfterLimits,
            "continue_after_restarts": settings.continueAfterRestarts,
            "pick_account_for_new_threads": settings.pickAccountForNewThreads,
            "switch_accounts_at_limits": settings.switchAccountsAtLimits,
            "computer_use": settings.computerUse,
            "answer_dialogs": settings.answerDialogs,
            "auto_approve": settings.autoApprove,
            "auto_update": settings.autoUpdate,
        ]
        core.send("set_all_servers", json) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Moves the server to `index` among the others, on every device.
    func moveServer(_ server: Server, to index: Int) {
        var moved = servers
        guard let from = moved.firstIndex(where: { $0.id == server.id }) else { return }
        let server = moved.remove(at: from)
        moved.insert(server, at: min(max(index, 0), moved.count))
        servers = moved
        core.send("set_server_order", ["servers": moved.map(\.id)]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    func removeServer(_ server: Server) {
        core.send("remove_server", ["server_id": server.id]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Removes the server if it is still the account's, and deletes every copy of its threads.
    func deleteServerCompletely(_ server: Server) {
        core.send("delete_server_completely", ["server_id": server.id]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// The connected servers that can take over the removed server's bots.
    func botTakers(of removed: Server) -> [Server] {
        removed.botTakers.compactMap { server($0) }
    }

    /// Has the taker take over the removed server's bots, their routines paused.
    func restoreBots(of removed: Server, to taker: Server) {
        guard restoringBots[removed.id] == nil else { return }
        restoringBots[removed.id] = taker.id
        let finished: () -> Void = { [weak self] in self?.restoringBots[removed.id] = nil }
        request(taker.id, ["type": "restore_bots", "origin": removed.id], done: finished, failed: finished)
    }

    // MARK: Projects

    /// Adds the folder as a project and opens a thread in it. A folder that is a project
    /// already is opened where it was left.
    func addProject(serverID: String, path: String) {
        let trimmed = path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
        if let project = projects.first(where: { $0.serverID == serverID && $0.path == trimmed }) {
            return goTo(project)
        }
        let name = CoreBridge.pathName(trimmed)
        core.send("request", ["server_id": serverID, "request": ["type": "add_project", "path": path]]) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success:
                awaitedFolder = (serverID, trimmed)
                pickAwaitedFolder()
            case .failure(let error):
                show(Toast(title: "Couldn't add \(name)", description: error.message, failed: true))
            }
        }
    }

    private func pickAwaitedFolder() {
        guard let folder = awaitedFolder,
              let project = projects.first(where: { $0.serverID == folder.serverID && $0.path == folder.path })
        else { return }
        awaitedFolder = nil
        openThread(in: project)
    }

    /// Opens a thread in the project: the open draft, moved into it, or a new one.
    private func openThread(in project: Project) {
        closeSettings()
        guard let draft = selectedDraft, !isSending(draft) else { return startNewThread(in: project) }
        setNewThreadProject(project.id)
        threadsShown += 1
    }

    /// Goes to the project's latest thread that is still going, or opens a new one in it.
    private func goTo(_ project: Project) {
        guard let thread = listedThreads.first(where: { $0.projectID == project.id }) else { return openThread(in: project) }
        closeSettings()
        show(.thread(thread.id))
    }

    /// Opens the panel on the ways to add a project, after the servers when there is a choice.
    func addProject() {
        openPanel(addProjectPage)
    }

    var addProjectPage: PanelPage {
        let connected = servers.filter { $0.state == .connected }
        guard connected.count == 1, let server = connected.first else { return .servers }
        return .sources(server.id)
    }

    /// Whether the server can start a project from a name or from GitHub.
    func startsProjects(_ server: Server?) -> Bool {
        (server?.protocolVersion ?? 0) >= 5
    }

    /// With `icons`, the images that can be a project's icon are listed too.
    func browse(serverID: String, query: String, done: @escaping (Result<FolderListing, CoreBridge.CoreError>) -> Void) {
        core.send("browse", ["server_id": serverID, "query": query]) { result in
            done(result.map { FolderListing(json: $0) })
        }
    }

    /// The images in the project's folder that fit `query`, the best first.
    func images(of project: Project, query: String, done: @escaping (Result<[ProjectImage], CoreBridge.CoreError>) -> Void) {
        core.send("project_images", ["server_id": project.serverID, "project_id": project.id, "query": query]) { result in
            done(result.map { $0.objects("images").map(ProjectImage.init) })
        }
    }

    /// Where the image is on this device, fetched from the project's server the first time.
    @MainActor func file(of image: ProjectImage, in project: Project) async -> String? {
        await withCheckedContinuation { done in
            core.send("project_image", ["server_id": project.serverID, "project_id": project.id, "path": image.inside]) { result in
                guard case .success(let answer) = result else { return done.resume(returning: nil) }
                done.resume(returning: answer.string("file"))
            }
        }
    }

    func readGitHub(_ serverID: String) {
        core.send("request", ["server_id": serverID, "request": ["type": "github_status"]]) { [weak self] result in
            guard case .success(let answer) = result else { return }
            self?.heard(github: answer, serverID: serverID)
        }
    }

    private func heard(github answer: JSON, serverID: String) {
        guard let state = GitHubState(rawValue: answer.string("state")), github[serverID] != state else { return }
        github[serverID] = state
        defaults.set(state.rawValue, forKey: "github-\(serverID)")
    }

    func isOn(_ integration: Integration) -> Bool {
        preferences.bool(integration.preference, or: integration.onByDefault)
    }

    func setIntegration(_ integration: Integration, on: Bool) {
        preferences.set(integration.preference, on)
    }

    /// Why Linear can't be shown here, when it can't.
    var linearUnavailable: String? {
        guard let target = panelTarget, let server = server(target.serverID) else { return nil }
        if let note = removedNote(server.id) { return note }
        return server.protocolVersion >= 12 ? nil : "Update \(server.shortName) to connect it to Linear."
    }

    /// The panel's server is connected to a Linear workspace.
    var linearConnected: Bool {
        guard isOn(.linear), let target = panelTarget, linearUnavailable == nil else { return false }
        return !linear.connected(target.serverID).isEmpty
    }

    /// Why Ricrac can't be shown here, when it can't.
    var ricracUnavailable: String? {
        guard let target = panelTarget, let server = server(target.serverID) else { return nil }
        if let note = removedNote(server.id) { return note }
        return server.protocolVersion >= 29 ? nil : "Update \(server.shortName) to connect it to Ricrac."
    }

    /// The panel's server is connected to a Ricrac workspace.
    var ricracConnected: Bool {
        guard isOn(.ricrac), let target = panelTarget, ricracUnavailable == nil else { return false }
        return !ricrac.connected(target.serverID).isEmpty
    }

    /// Asks the server for its GitHub repositories, unless it listed them in the last minute or
    /// `fresh` asks again anyway. The ones it listed before stay until it answers.
    func loadRepos(_ serverID: String, fresh: Bool = false) {
        guard !listingRepos.contains(serverID) else { return }
        if !fresh, let listed = reposListed[serverID], Date().timeIntervalSince(listed) < 60 { return }
        listingRepos.insert(serverID)
        repoErrors[serverID] = nil
        core.send("request", ["server_id": serverID, "request": ["type": "github_repos"]]) { [weak self] result in
            guard let self else { return }
            listingRepos.remove(serverID)
            switch result {
            case .success(let answer) where answer.string("type") == "repos":
                repos[serverID] = answer.objects("repos").map { Repo(json: $0) }
                reposListed[serverID] = Date()
            case .success(let answer):
                repos[serverID] = nil
                heard(github: answer, serverID: serverID)
            case .failure(let error):
                repoErrors[serverID] = error.message
            }
        }
    }

    /// Makes the project and opens a thread in it. The panel waits, so that a name that is taken
    /// can be changed, or what has the name opened.
    func newProject(named name: String, on serverID: String) {
        guard addingProject == nil else { return }
        addingProject = AddingProject(serverID: serverID, name: name)
        panelNotice = nil
        add(["type": "new_project", "name": name, "ask_when_taken": true], on: serverID, arrived: { [weak self] project in
            self?.addingProject = nil
            self?.projectTaken = nil
            self?.openThread(in: project)
        }, taken: { [weak self] taken in
            guard let self else { return }
            addingProject = nil
            guard panel != nil else { return errorMessage = takenNotice(taken) }
            projectTaken = taken
        }, failed: { [weak self] error in
            guard let self else { return }
            addingProject = nil
            projectTaken = nil
            guard panel != nil else { return alert(error) }
            panelNotice = error.message
        })
    }

    /// What has the folder a new project would have.
    func takenNotice(_ taken: ProjectTaken) -> String {
        let path = server(taken.serverID)?.shown(taken.path) ?? taken.path
        return taken.projectID == nil ? "\(path) already exists." : "\(path) is already a project."
    }

    /// Opens a thread in the project that has the folder a new project would have.
    func openTaken(_ taken: ProjectTaken) {
        guard let project = project(taken.projectID) else { return }
        projectTaken = nil
        openThread(in: project)
    }

    func clearPanelNotice() {
        panelNotice = nil
        projectTaken = nil
    }

    /// Clones the repository while the toast over the thread says so, and opens a thread in it
    /// once it is there. Someone who has gone elsewhere meanwhile is offered the thread instead.
    /// `folder` names its folder instead of the repository.
    func clone(_ repo: String, on serverID: String, folder: String? = nil) {
        let server = server(serverID)
        let into = [server?.projectsFolderShown ?? "~/projects", folder].compactMap { $0 }.joined(separator: "/")
        let on = server.map { " on \($0.shortName)" } ?? ""
        show(Toast(title: "Cloning \(repo)", description: "Into \(into)\(on)", pending: true))
        threadsShown += 1
        let from = selection
        var request: JSON = ["type": "clone_repo", "repo": repo, "ask_when_taken": true]
        if let folder { request["folder"] = folder }
        add(request, on: serverID, arrived: { [weak self] project in
            guard let self else { return }
            guard selection == from else {
                return show(Toast(title: "Cloned \(repo)", description: project.path, projectID: project.id))
            }
            show(Toast(title: "Cloned \(repo)", description: project.path))
            openThread(in: project)
        }, taken: { [weak self] taken in
            guard let self else { return }
            let path = self.server(serverID)?.shown(taken.path) ?? taken.path
            let retry = CloneRetry(repo: repo, serverID: serverID, folder: taken.freeName)
            show(Toast(title: "Couldn't clone \(repo)", description: "\(path) is another repository.", failed: true, cloneAs: retry))
        }, failed: { [weak self] error in
            self?.show(Toast(title: "Couldn't clone \(repo)", description: error.message, failed: true))
        })
    }

    /// Clones the toast's repository again, into the folder it offers.
    func cloneAgain() {
        guard let retry = toast?.cloneAs else { return }
        toast = nil
        clone(retry.repo, on: retry.serverID, folder: retry.folder)
    }

    private func add(
        _ request: JSON, on serverID: String, arrived: @escaping (Project) -> Void,
        taken: @escaping (ProjectTaken) -> Void, failed: @escaping (CoreBridge.CoreError) -> Void
    ) {
        core.send("request", ["server_id": serverID, "request": request]) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let answer) where answer.string("type") == "project_taken":
                taken(ProjectTaken(serverID: serverID, json: answer))
            case .success(let answer):
                projectsAdded += 1
                awaitedProject = (answer.string("project_id"), arrived)
                openAwaitedProject()
            case .failure(let error):
                failed(error)
            }
        }
    }

    /// Does what was planned for the project that was just made, once the server has told about it.
    private func openAwaitedProject() {
        guard let awaited = awaitedProject, let project = project(awaited.id) else { return }
        awaitedProject = nil
        awaited.arrived(project)
    }

    // MARK: Branches

    /// Whether a turn is running in the project's folder, which is when its branch can't be
    /// switched.
    func isWorking(in project: Project) -> Bool {
        let working = { (thread: ThreadInfo) in thread.projectID == project.id && thread.running && thread.cwd == project.path }
        return threads.values.contains(where: working) || startedThreads.values.contains(where: working)
    }

    /// Whether the project's server is new enough to start threads in worktrees of their own.
    func canUseWorktrees(of project: Project) -> Bool {
        project.branch != nil && project.git?.hasCommit != false && (server(project.serverID)?.protocolVersion ?? 0) >= 6
    }

    /// Whether the open draft starts its thread in a new worktree.
    var draftUsesWorktree: Bool {
        guard let draft = selectedDraft, let project = project(draft.projectID) else { return false }
        return draft.worktree == true && canUseWorktrees(of: project)
    }

    /// The branch the open draft's worktree starts from: the one picked, the one picked last in
    /// its project, or the default one.
    var draftBase: String? {
        guard let draft = selectedDraft, let project = project(draft.projectID) else { return nil }
        return draft.base ?? defaults.string(forKey: "new.base-\(project.id)") ?? project.git?.defaultBranch ?? project.branch
    }

    /// The project and the base of the open draft's worktree, when its thread starts in one.
    var draftWorktreeKey: String? {
        guard draftUsesWorktree, let projectID = selectedDraft?.projectID, let base = draftBase else { return nil }
        return "\(projectID) \(base)"
    }

    /// What the open draft's worktree starts at: its base, or the remote's when that has commits
    /// the local one lacks.
    var draftStart: String? {
        guard let base = draftBase else { return nil }
        return draftWorktreeKey.flatMap { worktreeStarts[$0] } ?? base
    }

    /// Asks the project's server what the open draft's worktree would start at. With `fetch` the
    /// remote is asked first, and a fetch that fails is said.
    func readWorktreeStart(fetch: Bool) {
        guard let key = draftWorktreeKey, let base = draftBase, let project = project(selectedDraft?.projectID),
            (server(project.serverID)?.protocolVersion ?? 0) >= 13
        else { return }
        let request: JSON = ["type": "worktree_start", "project_id": project.id, "base": base, "fetch": fetch]
        core.send("request", ["server_id": project.serverID, "request": request]) { [weak self] result in
            guard let self, case .success(let answer) = result else { return }
            worktreeStarts[key] = answer.string("start")
            guard let problem = answer.optionalString("problem") else { return }
            show(Toast(checkoutID: project.checkoutID, title: "Couldn't fetch \(base)", description: problem, failed: true))
        }
    }

    /// The open draft's base, when its worktree would start from the remote's instead, which has
    /// commits the local one lacks.
    var draftBaseToPull: String? {
        guard let base = draftBase, let start = draftStart, start != base, let project = project(selectedDraft?.projectID),
            (server(project.serverID)?.protocolVersion ?? 0) >= 20
        else { return nil }
        return base
    }

    var pullingDraftBase: Bool {
        draftWorktreeKey.map(pullingBases.contains) ?? false
    }

    /// Brings the open draft's local base up to the remote's, for its worktree to start from it.
    func pullDraftBase() {
        guard let key = draftWorktreeKey, let base = draftBaseToPull, let project = project(selectedDraft?.projectID),
            pullingBases.insert(key).inserted
        else { return }
        toast = nil
        let request: JSON = ["type": "update_base", "project_id": project.id, "base": base]
        core.send("request", ["server_id": project.serverID, "request": request]) { [weak self] result in
            guard let self else { return }
            pullingBases.remove(key)
            switch result {
            case .success(let answer):
                worktreeStarts[key] = answer.string("start")
                show(Toast(checkoutID: project.checkoutID, title: "Pulled \(base)"))
            case .failure(let error):
                show(Toast(checkoutID: project.checkoutID, title: "Couldn't pull \(base)", description: error.message, failed: true))
            }
        }
    }

    func setDraftWorktree(_ worktree: Bool) {
        updateDraft { $0.worktree = worktree }
        readGit(fetch: true)
    }

    func setDraftBase(_ branch: String) {
        updateDraft { $0.base = branch }
        guard let projectID = selectedDraft?.projectID else { return }
        defaults.set(branch, forKey: "new.base-\(projectID)")
    }

    /// Whether the project's server is new enough to list and switch branches.
    func canSwitchBranches(of project: Project) -> Bool {
        !isRemoved(project.serverID) && project.branch != nil && (server(project.serverID)?.protocolVersion ?? 0) >= 3
    }

    /// Opens the branch picker at once, on the branches last listed or on placeholders, and
    /// lists them again.
    func showBranches(of project: Project) {
        listedBranches = knownBranches[project.id].map { .success($0) }
        branchesProjectID = project.id
        showsBranches = true
        listBranches(of: project)
    }

    /// Lists the branches of the project the composer is on before the picker is opened.
    private func listComposerBranches() {
        guard let project = composerProject, canSwitchBranches(of: project) else { return }
        listBranches(of: project)
    }

    private func listBranches(of project: Project) {
        let request: JSON = ["type": "branches", "project_id": project.id]
        core.send("request", ["server_id": project.serverID, "request": request]) { [weak self] result in
            guard let self else { return }
            let listed = result.map { $0.objects("branches").map { Branch(json: $0) } }
            if case .success(let branches) = listed { knownBranches[project.id] = branches }
            guard branchesProjectID == project.id, showsBranches else { return }
            listedBranches = listed
        }
    }

    /// Checks the branch out in the project's folder, making it first if asked to. `done` gets
    /// what went wrong, if anything.
    func switchBranch(of project: Project, to name: String, create: Bool, done: @escaping (String?) -> Void) {
        let request: JSON = ["type": "switch_branch", "project_id": project.id, "branch": name, "create": create]
        core.send("request", ["server_id": project.serverID, "request": request]) { result in
            switch result {
            case .success: done(nil)
            case .failure(let error): done(error.message)
            }
        }
    }

    // MARK: Git

    /// Whether the project's server is new enough to commit, push and open pull requests, and
    /// still the account's.
    func canUseGit(of project: Project) -> Bool {
        !isRemoved(project.serverID) && (server(project.serverID)?.protocolVersion ?? 0) >= 4
    }

    /// Whether the project's folder is no git repository and its server can make it one.
    func canInitializeGit(of project: Project) -> Bool {
        !isRemoved(project.serverID) && !project.noProject && project.branch == nil && project.git == nil && (server(project.serverID)?.protocolVersion ?? 0) >= 16
    }

    func initializeGit(in project: Project) {
        guard initializingGit.insert(project.id).inserted else { return }
        let request: JSON = ["type": "init_repository", "project_id": project.id]
        core.send("request", ["server_id": project.serverID, "request": request]) { [weak self] result in
            self?.initializingGit.remove(project.id)
            guard case .failure(let error) = result else { return }
            self?.alert(error)
        }
    }

    /// Has the server read the repository git works in from here again, which the project then
    /// arrives with. With `fetch` the remote is asked first, and a fetch that fails is said.
    private func readGit(fetch: Bool = false, done: (([ChangedFile]) -> Void)? = nil) {
        if fetch { listComposerBranches() }
        guard let project = gitProject else { return }
        var request: JSON = ["type": "git_status", "project_id": project.id, "fetch": fetch]
        if let thread = selectedThread { request["thread_id"] = thread.id }
        core.send("request", ["server_id": project.serverID, "request": request]) { [weak self] result in
            switch result {
            case .success(let answer):
                if let problem = answer.optionalString("problem") {
                    let title = "Couldn't fetch from the remote"
                    self?.show(Toast(checkoutID: project.checkoutID, title: title, description: problem, failed: true))
                }
                done?(answer.objects("files").map { ChangedFile(json: $0) })
            // Only said when the user is waiting for the answer.
            case .failure(let error): if done != nil { self?.alert(error) }
            }
        }
    }

    /// What the run in the project's checkout is at, started here or from another client.
    func gitStage(in project: Project) -> GitStage? {
        if let stage = gitStages[project.checkoutID] { return stage }
        guard let thread = selectedThread, thread.projectID == project.id else { return nil }
        return thread.gitStage
    }

    /// What a run starts with, until your server says what it is at.
    private func firstStage(of action: String, in project: Project, written: Bool) -> GitStage {
        switch action {
        case "pull": return .pull
        case "push": return .push
        case "create_pr":
            let pushes = project.gitControl?.menu.contains { $0.action == "push" && $0.reason == nil } ?? false
            return pushes ? .push : .pullRequestText
        default: return written ? .commit : .message
        }
    }

    /// What a click on the git button does: the one action the repository calls for, at once.
    func runQuickGit(in project: Project) {
        guard let quick = project.gitControl?.quick, gitStage(in: project) == nil else { return }
        if let url = quick.url.flatMap({ URL(string: $0) }) {
            showPullRequest(url)
            return
        }
        guard let action = quick.action else {
            show(Toast(checkoutID: project.checkoutID, title: quick.hint ?? quick.label))
            return
        }
        startGit(action, in: project, confirm: quick.confirm)
    }

    /// What a pick from the menu does: a commit opens its sheet, the others happen at once.
    func chooseGit(_ item: GitMenuItem, in project: Project) {
        guard item.reason == nil, gitStage(in: project) == nil else { return }
        guard item.action == "commit" else { return startGit(item.action, in: project, confirm: item.confirm) }
        // A sheet takes its size from what it opens with, so the files come first.
        readGit { [weak self] files in
            self?.gitFiles = files
            self?.committingProject = project
        }
    }

    /// Runs the action, after asking where when it would push from the default branch.
    private func startGit(_ action: String, in project: Project, confirm: GitConfirm?) {
        guard let confirm else { return runGit(action, in: project) }
        pendingGit = PendingGit(project: project, action: action, confirm: confirm)
    }

    /// Carries on with the action that waited, on the default branch or on a branch made for it.
    func confirmGit(_ pending: PendingGit, onNewBranch: Bool) {
        runGit(pending.action, in: pending.project, message: pending.message, paths: pending.paths, newBranch: onNewBranch)
    }

    /// Has the project's server carry the action out. It writes the commit message when there
    /// is none, and the pull request. What it did, or what git refused, shows under the button.
    func runGit(_ action: String, in project: Project, message: String? = nil, paths: [String] = [], newBranch: Bool = false) {
        let checkoutID = project.checkoutID
        guard gitStage(in: project) == nil else { return }
        gitStages[checkoutID] = firstStage(of: action, in: project, written: message?.isEmpty == false && !newBranch)
        toast = nil
        var command: JSON = [
            "server_id": project.serverID, "project_id": project.id, "action": action, "paths": paths, "new_branch": newBranch,
        ]
        if let message, !message.isEmpty { command["message"] = message }
        if let thread = selectedThread, thread.projectID == project.id { command["thread_id"] = thread.id }
        core.send("git_run", command) { [weak self] result in
            guard let self else { return }
            self.gitStages[checkoutID] = nil
            switch result {
            case .success(let done):
                let toast = Toast(
                    checkoutID: checkoutID, title: done.string("title"), description: done.optionalString("description"),
                    url: done.optionalString("url"), next: done.optionalString("next")
                )
                self.show(toast)
            case .failure(let error):
                self.show(Toast(checkoutID: checkoutID, title: "Git stopped", description: error.message, failed: true))
            }
        }
    }

    /// What worked goes away by itself; what failed or is still under way stays until it is
    /// closed or replaced.
    private func show(_ toast: Toast, lasting seconds: Double = 10) {
        self.toast = toast
        guard !toast.failed, !toast.pending else { return }
        let serial = toastSerial
        toastCountdown.start(seconds) { [weak self] in
            if self?.toastSerial == serial { self?.toast = nil }
        }
    }

    /// A line that goes away by itself.
    func showNotice(_ title: String) {
        show(Toast(title: title))
    }

    /// Says what a shortcut did for a moment, beside whatever toast is up.
    func flash(_ notice: Notice) {
        self.notice = notice
        let serial = noticeSerial
        noticeCountdown.start(1.5) { [weak self] in
            if self?.noticeSerial == serial { self?.notice = nil }
        }
    }

    func dismissNotice() {
        notice = nil
    }

    /// Stops the toasts going away by themselves while `holder` holds them, as the pointer over
    /// one does, and lets them go on with the time they had left once nothing does.
    func holdToasts(_ held: Bool, by holder: String) {
        if held { toastHolds.insert(holder) } else { toastHolds.remove(holder) }
        toastCountdown.hold(!toastHolds.isEmpty)
        noticeCountdown.hold(!toastHolds.isEmpty)
    }

    /// Says what didn't work, until it is closed.
    func showFailure(_ title: String, description: String? = nil) {
        show(Toast(title: title, description: description, failed: true))
    }

    func dismissToast() {
        if let serverID = toast?.serverID { dismissedOutages.insert(serverID) }
        toast = nil
    }

    /// The action a toast says comes next, like the push after a commit.
    func runNextGit() {
        guard let toast, let next = toast.next else { return }
        guard let project = gitProject, project.checkoutID == toast.checkoutID else { return }
        let confirm = project.gitControl?.menu.first { $0.action == next }?.confirm
        self.toast = nil
        startGit(next, in: project, confirm: confirm)
    }

    /// Opens a thread in the project a toast is about.
    func openToastProject() {
        guard let project = project(toast?.projectID) else { return }
        toast = nil
        openThread(in: project)
    }

    /// What the agents spent on the connected `servers`, or all of them, in the last `buckets`
    /// spans of `bucketSeconds`, by this device's clock. `kept` answers at once with what was last
    /// read.
    func loadUsage(
        bucketSeconds: Int, buckets: Int, kept: Bool, servers: Set<String>?,
        reply: @escaping (Result<UsageReport, CoreBridge.CoreError>) -> Void
    ) {
        var command: JSON = [
            "bucket_secs": bucketSeconds, "buckets": buckets, "utc_offset_secs": TimeZone.current.secondsFromGMT(), "kept": kept,
        ]
        if let servers { command["servers"] = Array(servers) }
        core.send("usage", command, read: UsageReport.init, reply: reply)
    }

    /// What was done on the connected `servers`, or all of them, in the last `buckets` spans of
    /// `bucketSeconds`. `kept` answers at once with what was last read.
    func loadActivity(
        bucketSeconds: Int, buckets: Int, kept: Bool, servers: Set<String>?,
        reply: @escaping (Result<ActivityReport, CoreBridge.CoreError>) -> Void
    ) {
        var command: JSON = [
            "bucket_secs": bucketSeconds, "buckets": buckets, "utc_offset_secs": TimeZone.current.secondsFromGMT(), "kept": kept,
        ]
        if let servers { command["servers"] = Array(servers) }
        core.send("activity", command, read: ActivityReport.init, reply: reply)
    }

    /// How much of their plans the agents' accounts on the connected `servers`, or all of them,
    /// have used, as the servers read it now. `kept` answers at once with what was last read.
    func loadLimits(
        kept: Bool, servers: Set<String>?, reply: @escaping (Result<LimitsReport, CoreBridge.CoreError>) -> Void
    ) {
        var command: JSON = ["kept": kept]
        if let servers { command["servers"] = Array(servers) }
        core.send("limits", command, read: LimitsReport.init, reply: reply)
    }

    /// Picks the model and effort a writer of the server runs; without either, the server picks.
    /// An effort the new model doesn't take goes back to automatic.
    func setWriter(_ purpose: WriterPurpose, model: String?, effort: String?, on server: Server) {
        var command: JSON = ["server_id": server.id, "purpose": purpose.rawValue]
        if let model { command["model"] = model }
        let takes = server.writerModels.first { $0.id == model }?.writerEfforts.contains { $0 == effort } ?? false
        if let effort, takes { command["effort"] = effort }
        core.send("set_writer", command) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Says how the server's writer names branches. Without instructions the server goes back
    /// to its own.
    func setBranchInstructions(_ instructions: String?, on server: Server) {
        var command: JSON = ["server_id": server.id]
        if let instructions { command["instructions"] = instructions }
        core.send("set_branch_instructions", command) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Has the server name its branches its own way again.
    func resetBranchNames(on server: Server) {
        core.send("reset_branch_names", ["server_id": server.id]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Has the server end the names of the branches it makes with random characters.
    func setRandomBranchSuffix(_ enabled: Bool, on server: Server) {
        core.send("set_random_branch_suffix", ["server_id": server.id, "enabled": enabled]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    /// Sets the shell script that runs in every new worktree of the project, or takes it away.
    func setSetup(of project: Project, to script: String) {
        var change: JSON = ["type": "set_project_setup", "project_id": project.id]
        if !script.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { change["script"] = script }
        request(project.serverID, change)
    }

    func removeProject(_ project: Project) {
        request(project.serverID, ["type": "remove_project", "project_id": project.id])
    }

    /// Makes an image on the project's server its icon. Without one, the project goes back to the
    /// icon found in its folder.
    func setIcon(of project: Project, to path: String?) {
        var command: JSON = ["server_id": project.serverID, "project_id": project.id]
        if let path { command["path"] = path }
        core.send("set_project_icon", command) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
        }
    }

    // MARK: Settings

    func openSettings(_ section: SettingsSection = .general, target: String? = nil) {
        guard account.signedIn else { return }
        showsUsage = false
        settings = section
        settingsTarget = target
    }

    func closeSettings() {
        settings = nil
        settingsTarget = nil
        settingsQuery = ""
        settingsLit = nil
    }

    /// Opens what the settings' search found, scrolled to and lit until it fades.
    func openSettingsFound(_ entry: SettingsEntry) {
        openSettingsLit(entry.section, target: entry.id)
    }

    /// Opens the settings at the group or item `target`, scrolled to and lit until it fades.
    func openSettingsLit(_ section: SettingsSection, target: String) {
        openSettings(section, target: target)
        settingsLighting += 1
        let lighting = settingsLighting
        settingsLit = target
        DispatchQueue.main.asyncAfter(deadline: .now() + FindState.litFor) { [weak self] in
            guard let self, self.settingsLighting == lighting else { return }
            self.settingsLit = nil
        }
    }

    func openUsage() {
        guard account.signedIn else { return }
        closeSettings()
        showsUsage = true
    }

    /// What Esc does when the focused view claims nothing: drops a dictation, leaves a route, restores
    /// the maximized right panel, closes a bot's page, or hides a right panel that only has its blank tab. Nothing while
    /// the command panel, the viewer or the branches have it.
    var escapes: (() -> Void)? {
        guard panel == nil, viewing == nil, expandedPage == nil, !showsBranches else { return nil }
        if dictation.shown { return { [self] in dictation.cancel() } }
        if settings != nil || showsUsage || newBot != nil { return { [self] in closeRoute() } }
        #if os(macOS)
        // A chat's settings are a page on the Mac, which Esc leaves as the others.
        if editingBotID != nil || editingGroupID != nil { return { [self] in closeRoute() } }
        #endif
        if let code = codeFindWithKeys, code.shown { return { code.close() } }
        if find.active { return { [self] in closeFind() } }
        if rightPanel.isMaximized { return { [self] in rightPanel.toggleMaximized() } }
        if shownPage != nil { return { [self] in closePage() } }
        if rightPanel.isOpen, rightPanel.tabs.isBlank { return { [self] in rightPanel.isOpen = false } }
        return nil
    }

    /// Leaves the settings, the usage, New Bot or a chat's settings for the threads.
    func closeRoute() {
        closeSettings()
        showsUsage = false
        newBot = nil
        editingBotID = nil
        editingGroupID = nil
    }

    // MARK: Command panel

    func openPanel(_ page: PanelPage) {
        guard account.signedIn, !servers.isEmpty || !removedServers.isEmpty else { return }
        panel = page
        panelShows = page
        panelOpenings += 1
        readGitHubOfServers()
    }

    func readGitHubOfServers() {
        for server in servers where server.state == .connected && startsProjects(server) {
            if github[server.id] == nil {
                github[server.id] = defaults.string(forKey: "github-\(server.id)").flatMap(GitHubState.init)
            }
            readGitHub(server.id)
        }
    }

    func closePanel() {
        guard panel != nil else { return }
        panel = nil
        panelShows = nil
        clearPanelNotice()
        composerFocus += 1
    }

    // MARK: Threads

    func select(_ new: Selection) {
        if case .thread(let id) = new, core.elsewhere(id), showsElsewhere?(id) == true { return }
        lastSelection = nil
        selectionAsked = false
        showsUsage = false
        let reopens = selectedThread != nil && openThreadID == nil
        newBot = nil
        #if os(macOS)
        // A chat's settings page goes for the chat picked, as New Bot does.
        editingBotID = nil
        editingGroupID = nil
        #endif
        guard new != selection || reopens else { return }
        closeFind()
        leaveOpenThread()
        let left = selectedDraft
        switch new { case .draft(let id), .thread(let id): takeLatest(id) }
        selection = new
        if new != revealedThreadID.map(Selection.thread) { revealedThreadID = nil }
        steppedTo = nil
        if let left, isLeftEmpty(left) { removeDraft(left.id) }
        openedDraftPreview = selectedDraft.flatMap { preview(of: $0) }
        activity = Activity()
        transcriptIsEmpty = true
        transcriptIsLoading = false
        rightPanel.turns = []
        rightPanel.showAgents()
        agents = []
        guard case .thread(let id) = new, let thread = anyThread(id) else {
            transcript.begin(threadID: nil)
            showSendingMessage()
            ensureDraftProject()
            readGit(fetch: true)
            refreshComposerModels()
            return
        }
        open(thread)
    }

    private func leaveOpenThread() {
        guard let open = openThreadID else { return }
        if activity.running { keepFollowUp(open) }
        transcript.leave { keepPlace($0, threadID: open) }
        core.send("close_thread", ["thread_id": open])
        threadMedia[open] = nil
        threadHighlights[open] = nil
        openThreadID = nil
    }

    /// Has the core open the transcript of the thread, or of its agent, where it was left.
    func keepPlace(_ place: TranscriptPlace?, threadID: String, agentID: String? = nil) {
        var command: [String: Any] = ["thread_id": threadID]
        command["agent_id"] = agentID
        command["at"] = place?.json
        core.send("keep_place", command)
    }

    /// A draft whose first message is still on its way shows it as it was sent.
    private func showSendingMessage() {
        guard let sending = selectedDraft.flatMap({ sendingDrafts[$0.id] }) else { return }
        activity = sending.activity
        transcript.setActivity(activity)
        transcript.setPending(sending.text, attachments: sending.attachments)
        transcriptIsEmpty = false
    }

    /// How long switching to a thread waits for its rows from the cache, so that the window never
    /// shows its header over the rows of the thread before.
    private static let openingWait: TimeInterval = 0.15
    /// How long after that the rows before stay, so that nothing flashes when the thread's come a
    /// moment later. One that takes longer, as its server has to send them, shows that it loads.
    private static let keepsRowsFor: TimeInterval = 0.1

    private func open(_ thread: ThreadInfo) {
        openThreadID = thread.id
        if toast?.alert?.threadID == thread.id { toast = nil }
        alertPresenter?.threadOpened(serverId: thread.serverID, threadId: thread.id)
        activity = Activity(thread: thread)
        transcript.begin(threadID: thread.id, keepingRows: true)
        transcriptIsEmpty = transcript.isEmpty
        core.openThread(serverID: thread.serverID, threadID: thread.id, wait: Self.openingWait) { [weak self] result in
            guard case .failure = result, let self, self.transcript.threadID == thread.id else { return }
            self.transcript.dropKeptRows(failed: true)
            self.showWhatLoaded()
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.keepsRowsFor) { [weak self] in self?.showLoading(thread.id) }
        core.send("mark_seen", ["thread_id": thread.id])
        readGit(fetch: true)
    }

    private func showLoading(_ threadID: String) {
        guard transcript.threadID == threadID, transcript.isLoading else { return }
        transcript.dropKeptRows()
        transcriptIsLoading = true
        restorePending()
    }

    /// Assigns only what changes: every assignment makes the views that read it update, and rows
    /// arrive many times a second.
    private func showWhatLoaded() {
        let isEmpty = transcript.isEmpty
        if transcriptIsEmpty != isEmpty { transcriptIsEmpty = isEmpty }
        if transcriptIsLoading, !transcript.isLoading { transcriptIsLoading = false }
    }

    /// What the toolbar button and ⌘N do: with one project there is nothing to pick and the draft
    /// opens at once, without one it starts without a project, and with more the panel asks which.
    func newThread() {
        let picked = pickableProjects.filter { !$0.noProject }
        guard picked.count > 1 else { return startNewThread(in: picked.first ?? preferredCopy(of: Project.noProjectKey)) }
        openPanel(.projects)
    }

    /// Opens an empty draft. The one that was open stays in the sidebar if something was written
    /// in it.
    func startNewThread(in project: Project? = nil) {
        openEmptyDraft()
        if let project, startsThreads(in: project) { setNewThreadProject(project.id) }
        threadsShown += 1
    }

    /// Opens a thread or the draft it is still sent from, which a toast says started.
    func openToastThread() {
        guard let id = toast?.threadID else { return }
        toast = nil
        if anyThread(id) != nil { return show(.thread(id)) }
        if threadDrafts.contains(where: { $0.id == id }) { show(.draft(id)) }
    }

    /// Whether a thread can start in the project: it is one of the account's servers'.
    func startsThreads(in project: Project?) -> Bool {
        guard let project else { return false }
        return !isRemoved(project.serverID)
    }

    /// Opens a draft of a new thread that goes on from the open one, whose server was removed, in
    /// its project on a server that has it, or else in "No project".
    func continueOnAnotherServer() {
        guard let thread = selectedThread, isRemoved(thread.serverID) else { return }
        let from = ContinuedThread(origin: thread.serverID, threadID: thread.id, title: thread.title)
        startNewThread(in: continuation(of: project(thread.projectID)) ?? preferredCopy(of: Project.noProjectKey))
        updateDraft { $0.from = from }
        composerFocus += 1
    }

    /// The removed server's project on a server that has it: the same repository, or else a folder
    /// of the same name, for an older copy that doesn't say its repository.
    private func continuation(of project: Project?) -> Project? {
        guard let project else { return nil }
        if let copy = preferredCopy(of: project.key) { return copy }
        let named = projects.first { !isRemoved($0.serverID) && $0.name == project.name }
        return named.flatMap { preferredCopy(of: $0.key) }
    }

    /// The open draft starts a thread of its own, not one that goes on from a removed server's.
    func dropContinuation() {
        updateDraft { $0.from = nil }
    }

    /// Opens a thread or a draft and brings it to the front.
    func show(_ selection: Selection) {
        select(selection)
        threadsShown += 1
    }

    /// Opens the thread and brings its row into sight in the sidebar.
    func reveal(_ threadID: String) {
        show(.thread(threadID))
        revealedThreadID = threadID
    }

    /// Opens the thread an alert or a widget is about, over the settings, a bot's page or a panel
    /// that covers it, or once it is known.
    func openThread(serverId: String, threadId: String, compose: Bool = false) {
        closeSettings()
        if compose { composeAsked = threadId }
        guard let thread = anyThread(threadId), thread.serverID == serverId else {
            lastSelection = threadId
            selectionAsked = true
            return
        }
        selectionAsked = false
        if let open = openPage { leavePage(open) }
        if let bot = bot(ofChat: threadId) { leftPages[bot.id] = nil }
        editingBotID = nil
        if rightPanel.coversThread || rightPanel.isMaximized { rightPanel.isOpen = false }
        reveal(threadId)
        if let dialog = thread.dialogs.first { openScreen(on: dialog, of: thread) }
    }

    // MARK: Notifications

    func setNotificationSettings(_ settings: NotificationSettings) {
        notificationSettings = settings
        core.send("set_notifications", ["settings": settings.json])
    }

    /// Shows an alert inside the client, where the core said to, and has the platform show the rest.
    /// What failed or is still under way keeps its toast.
    private func present(_ event: AlertEvent) {
        alertPresenter?.present(event)
        guard event.shown.toast, isFront(), toast.map({ !$0.failed && !$0.pending }) ?? true else { return }
        let alert = event.alert
        show(
            Toast(
                title: alert.threadTitle,
                alert: AlertToast(
                    kind: alert.kind, serverID: alert.serverId, threadID: alert.threadId, project: alert.project,
                    serverName: event.serverName
                )
            ),
            lasting: 6)
    }

    /// Where the client goes when what was open is gone.
    func openEmptyDraft() {
        select(.draft(emptyDraft().id))
    }

    func setNewThreadProject(_ id: String?) {
        moveDraft(to: id)
        uploadToComposerServer()
        readGit(fetch: true)
    }

    func discard(_ draft: ThreadDraft) {
        guard !isSending(draft), let index = threadDrafts.firstIndex(where: { $0.id == draft.id }) else { return }
        let wasOpen = selection == .draft(draft.id)
        let draft = threadDrafts.remove(at: index)
        saveThreadDrafts(without: shownElsewhere(draft.id) ? [] : [draft.id])
        showUndo(UndoNotice(kind: .discard(draft, at: index, wasOpen: wasOpen), threadIDs: [], text: "Discarded"))
        guard wasOpen else { return }
        if let next = threadDrafts.last(where: { !isSending($0) }) { return select(.draft(next.id)) }
        if let next = (listedActive + listedWorking).first(where: { !isChat($0.id) }) { return select(.thread(next.id)) }
        openEmptyDraft()
    }

    var canSend: Bool {
        if let asking { return composerServer?.state == .connected && canGoOn(asking) }
        guard sendingDrafts[draftKey] == nil, let server = composerServer, server.state == .connected else { return false }
        if selectedThread == nil && project(selectedDraft?.projectID) == nil { return false }
        // It goes along to the server the thread is on its way to, and is sent there.
        if selectedThread?.moving?.underWay == true { return false }
        guard attachments.allSatisfy({ $0.state == .ready && $0.serverID == server.id }) else { return false }
        return hasMessage
    }

    /// Whether the composer holds something to send, whether or not it can be sent now.
    var hasMessage: Bool {
        !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty
    }

    /// Why a message with these attachments can't be sent yet.
    var attachmentsHold: String? {
        if attachments.contains(where: { if case .failed = $0.state { true } else { false } }) {
            return "Try the attachment that failed again, or remove it"
        }
        return attachments.contains { $0.state != .ready } ? "Waiting for the attachments to upload" : nil
    }

    /// Whether a message sent while the agent works steers the turn that runs instead of waiting for it.
    var steers: Bool {
        get { preferences.bool(AppStore.steersKey, or: true) }
        set { preferences.set(AppStore.steersKey, newValue) }
    }
    static let steersKey = "send.steers"

    /// Sends what is written. While the agent works, an `alternate` message steers when the
    /// setting queues, and queues when it steers. Once the core has it, the client goes on to `next`.
    func send(alternate: Bool = false, then next: AfterSending = .stay) {
        if let asking { return goOn(asking) }
        guard canSend else { return }
        let written = draft
        let text = written.trimmingCharacters(in: .whitespacesAndNewlines)
        let attached = attachments
        let key = draftKey
        let (paths, shown) = (attached.compactMap(\.path), attached.map(\.attached))
        var command: JSON = ["text": text, "attachments": paths, "shown": OutgoingMessage.shown(shown)]
        let existing = selectedThread
        // Another model can't join the turn that runs.
        let switchesTo = existing?.pick?.switchesTo
        let steers = existing != nil && self.steers != alternate && switchesTo == nil
        if let thread = existing, startsSideChats && AppStore.asksOnTheSide(text) || forks(thread) && AppStore.asksToFork(text) {
            command["server_id"] = thread.serverID
            command["thread_id"] = thread.id
            return askApart(command, key: key, attached: attached)
        }
        if let thread = existing {
            command["server_id"] = thread.serverID
            command["thread_id"] = thread.id
            command["now"] = steers
        } else {
            guard let draft = selectedDraft, let project = project(draft.projectID), let model = composerModel else {
                errorMessage = "No provider is installed. Install Claude Code, Codex, Antigravity or OpenCode on your server and try again."
                return
            }
            var settings: JSON = [
                "project_id": project.id,
                "agent": model.agent.rawValue,
                "model": composerContext?.model ?? model.id,
                "agent_account": composerAccount?.id ?? model.agent.rawValue,
                "access": draft.access.rawValue,
            ]
            if let effort = composerEffort { settings["effort"] = effort }
            if draftUsesWorktree, let base = draftBase {
                var worktree: JSON = ["base": base]
                settings["worktree"] = worktree
            }
            if let from = draft.from { settings["from"] = ["origin": from.origin, "thread_id": from.threadID] }
            if let group = draftServerGroup { settings["server_group"] = group.id }
            settings["id"] = draft.id
            command["server_id"] = project.serverID
            command["new_thread"] = settings
            let sending = OutgoingMessage(
                text: text, paths: paths, attachments: shown, serverID: project.serverID, threadID: draft.id, startsThread: true
            )
            sendingDrafts[draft.id] = sending
            if workingShelf { revealedThreadID = draft.id }
            activity = sending.activity
            transcript.setActivity(activity)
        }
        // Sending can move the thread in the sidebar.
        let goOn = goingOn(to: next)
        draft = ""
        attachmentsByKey[key] = nil
        // The server queues what is sent while the agent works, unless the message steers it.
        let queued = existing != nil && activity.running && !steers
        // Otherwise the message starts the agent, which shows at work under it at once, as it will
        // once the server has the message, so that the line doesn't push the message up then.
        if existing != nil, let starting = activity.startedBySending {
            activity = starting
            startedBySending = starting
            transcript.setActivity(starting)
        }
        let known = shownSpans(of: text, in: written)
        transcript.setPending(text, attachments: attached.map(\.attached), queued: queued, skills: known ?? [], switchesTo: switchesTo)
        if known == nil {
            readSkillSpans(in: text) { [weak self] spans, _ in
                self?.transcript.setPendingSkills(spans, of: text, attachments: attached.map(\.attached), queued: queued, switchesTo: switchesTo)
            }
        }
        transcriptIsEmpty = false
        let serverID = command["server_id"] as? String ?? ""
        core.send("send", command) { [weak self] result in
            guard let self else { return }
            guard case .failure(let error) = result else {
                if self.draftKey == key { goOn?() }
                return
            }
            // The core didn't take it, so it never left: it goes back to where it was written.
            let message = OutgoingMessage(
                text: text, paths: paths, attachments: shown, serverID: serverID, threadID: key, startsThread: existing == nil
            )
            self.putBack(message, attachments: attached)
            self.errorMessage = error.message
        }
    }

    /// What opens the place to go on to from the open thread or draft, worked out before it is left.
    private func goingOn(to next: AfterSending) -> (() -> Void)? {
        guard next != .stay else { return nil }
        let open = selectedThread
        let sent = selectedDraft
        let project = open.map { isChat($0.id) } == true ? nil : composerProject.flatMap { preferredCopy(of: $0.key) }
        let following = next == .nextThread ? ThreadInfo.following(open?.id, in: nextThreads) : []
        return { [weak self] in
            guard let self else { return }
            if let thread = following.lazy.compactMap({ self.anyThread($0) }).first(where: \.isAwake) { return self.show(.thread(thread.id)) }
            self.startNewThread(in: project)
            guard let sent else { return }
            self.startLike(sent)
            guard self.openToast.map({ !$0.failed && !$0.pending }) ?? true else { return }
            self.show(Toast(title: "Started in the background", threadID: sent.id), lasting: 5)
        }
    }

    /// Has the open draft start in a worktree as `sent` did, from the same branch.
    private func startLike(_ sent: ThreadDraft) {
        guard let draft = selectedDraft else { return }
        let base = draft.projectID == sent.projectID ? sent.base : draft.base
        guard draft.worktree != sent.worktree || draft.base != base else { return }
        updateDraft {
            $0.worktree = sent.worktree
            $0.base = base
        }
        readGit(fetch: true)
    }

    /// Starts a side chat of the open thread with what is written, and the files attached.
    func sendAsSideChat() {
        guard asking == nil, canSend, startsSideChats, let thread = selectedThread else { return }
        let attached = attachments
        let command: JSON = [
            "server_id": thread.serverID, "side_chat_of": thread.id, "text": draft.trimmingCharacters(in: .whitespacesAndNewlines),
            "attachments": attached.compactMap(\.path), "shown": OutgoingMessage.shown(attached.map(\.attached)),
        ]
        askApart(command, key: draftKey, attached: attached)
    }

    /// Starts the side chat or the fork the command asks for, and shows it.
    func askApart(_ command: JSON, key: String, attached: [Attachment]) {
        let text = command.string("text")
        var command = command
        command["attachments"] = attached.compactMap(\.path)
        command["shown"] = OutgoingMessage.shown(attached.map(\.attached))
        setText("", for: key)
        attachmentsByKey[key] = nil
        core.send("send", command) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let answer):
                self.openStartedSideChat(answer, attached: attached)
                self.openFork(answer)
            case .failure(let error):
                self.setText(text, for: key)
                self.attachmentsByKey[key] = attached.isEmpty ? nil : attached
                self.errorMessage = error.message
            }
        }
    }

    /// Takes in what the core has on its way. A draft's first message marks the draft as sending,
    /// a message that didn't reach its server yet says why once, and the open thread shows the
    /// message it has on its way, as after a restart.
    private func apply(outbox messages: [OutgoingMessage]) {
        outbox = messages
        for message in messages where message.startsThread && threadDrafts.contains(where: { $0.id == message.threadID }) {
            if sendingDrafts[message.threadID] != message { sendingDrafts[message.threadID] = message }
        }
        for message in messages {
            guard let error = message.error, shownOutboxErrors[message.id] != error else { continue }
            shownOutboxErrors[message.id] = error
            errorMessage = error
        }
        shownOutboxErrors = shownOutboxErrors.filter { id, _ in messages.contains { $0.id == id } }
        if !transcript.hasPending { showSendingMessage() }
        restorePending()
        showSendingInSideChat()
    }

    /// Shows the message the open thread has on its way, when nothing shows it.
    private func restorePending() {
        guard let threadID = openThreadID, transcript.threadID == threadID, !transcript.hasPending,
              let message = outbox.last(where: { $0.threadID == threadID }) else { return }
        restoredPendingID = message.id
        transcript.setPending(message.text, attachments: message.attachments)
        transcriptIsEmpty = false
    }

    /// A message reached its server. A draft's first one waits for the thread it started.
    private func sent(_ messageID: String, threadID: String, draftID: String?) {
        if restoredPendingID == messageID {
            restoredPendingID = nil
            transcript.setPending(nil)
            transcriptIsEmpty = transcript.isEmpty
        }
        guard let draftID else { return }
        // A server from before thread ids picks its own, and one whose thread was deleted starts another.
        if threadID != draftID { awaitedThreads[threadID] = draftID }
        openArrivedThreads()
    }

    /// Puts a message that won't be sent back in the composer it was written in, before what was
    /// written and attached there since, whose marks count on from the message's files.
    private func putBack(_ message: OutgoingMessage, attachments: [Attachment]? = nil) {
        let key = message.threadID
        takeLatest(key)
        if message.startsThread { sendingDrafts[key] = nil }
        if restoredPendingID == message.id { restoredPendingID = nil }
        let back = attachments
            ?? zip(message.paths, message.attachments).map { Attachment(path: $0, shown: $1, serverID: message.serverID) }
        // Every window's store hears that the core gave it back, the first one's before the others.
        if isPrimary || attachments != nil {
            let since = (drafts[key] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let written = AttachmentMarks.after(back.map(\.markedName), in: since, files: attachmentNames(key))
            setText(written.isEmpty ? message.text : "\(message.text)\n\n\(written)", for: key)
        }
        attachmentsByKey[key] = back + (attachmentsByKey[key] ?? [])
        if attachmentsByKey[key]?.isEmpty == true { attachmentsByKey[key] = nil }
        if let sideChat, sideChat.threadID == key { sideChat.takeBack() }
        guard draftKey == key else { return }
        transcript.setPending(nil)
        transcriptIsEmpty = transcript.isEmpty
        if message.startsThread { activity = Activity() }
        activity.rest(ifStill: startedBySending)
        startedBySending = nil
        transcript.setActivity(activity)
    }

    /// Replaces the drafts whose threads the client now has with them.
    private func openArrivedThreads() {
        for draft in threadDrafts {
            let awaited = awaitedThreads.first { $0.value == draft.id }?.key
            guard let thread = anyThread(draft.id) ?? awaited.flatMap(anyThread) else { continue }
            if let awaited { awaitedThreads[awaited] = nil }
            openNewThread(thread, draftID: draft.id)
        }
    }

    /// Replaces a draft with the thread its first message started. What was written or attached
    /// in the meantime stays in the composer, which is the thread's now. If the draft is still
    /// open, the thread opens in its place with the message kept on screen.
    private func openNewThread(_ thread: ThreadInfo, draftID: String) {
        let wasOpen = selection == .draft(draftID)
        sendingDrafts[draftID] = nil
        threadDrafts.removeAll { $0.id == draftID }
        saveThreadDrafts(without: [draftID])
        if thread.id != draftID {
            if let text = draftTexts.text(for: draftID) {
                setText(text, for: thread.id)
                setText("", for: draftID)
            }
            takeLatest(thread.id)
            attachmentsByKey[thread.id] = attachmentsByKey.removeValue(forKey: draftID)
            rightPanel.move(from: draftID, to: thread.id)
        }
        guard wasOpen else { return }
        selection = .thread(thread.id)
        openThreadID = thread.id
        transcript.adopt(threadID: thread.id)
        core.send("open_thread", ["server_id": thread.serverID, "thread_id": thread.id])
        core.send("mark_seen", ["thread_id": thread.id])
    }

    // MARK: Images and videos

    /// The file of an image or a video the open thread shows. The core fetches it from the
    /// thread's server if this Mac doesn't have it.
    func media(_ id: String, done: @escaping (URL?) -> Void) {
        fetchMedia(id) { done(try? $0.get()) }
    }

    /// The file, or why it can't be had.
    func fetchMedia(_ id: String, done: @escaping (Result<URL, Error>) -> Void) {
        guard let serverID = selectedThread?.serverID ?? composerServer?.id else {
            return done(.failure(CoreBridge.CoreError(message: "That server isn't connected. Try again when it is back.")))
        }
        core.send("media", ["server_id": serverID, "media_id": id]) { result in
            done(result.flatMap { value in
                guard let path = value["path"] as? String else { return .failure(CoreBridge.CoreError(message: "Something went wrong.")) }
                return .success(URL(filePath: path))
            }.mapError { $0 })
        }
    }

    func cancelMedia(_ id: String) {
        core.send("cancel_media", ["media_id": id])
    }

    func refreshMediaStorage() {
        core.send("storage") { [weak self] result in
            guard case .success(let value) = result else { return }
            let bytes = { (key: String) in (value[key] as? NSNumber)?.int64Value ?? 0 }
            self?.mediaStorage = MediaStorage(used: bytes("media_bytes"), limit: bytes("media_limit"))
        }
    }

    /// Removes the images and videos kept on this Mac. The servers still have them.
    func clearMedia() {
        core.send("clear_media") { [weak self] _ in self?.refreshMediaStorage() }
    }

    func stop() {
        guard let thread = selectedThread else { return }
        stop(threadID: thread.id)
    }

    /// Stops the thread's agent, and the agents it started, asking first while those work.
    func stop(threadID: String) {
        guard let thread = anyThread(threadID), !onRemovedServer(thread) else { return }
        guard let question = thread.children?.stopQuestion else { return stopNow(threadID: threadID) }
        stopping = StopQuestion(threadID: threadID, question: question)
    }

    func stopNow(threadID: String) {
        guard let thread = anyThread(threadID), !onRemovedServer(thread) else { return }
        request(thread.serverID, ["type": "stop", "thread_id": thread.id])
    }

    /// The agent the open thread's agent started that shows in the thread's place, read only.
    var shownAgent: AgentInfo? { rightPanel.shownAgent.flatMap { id in agents.first { $0.id == id } } }

    /// Allows or refuses a tool call the agent waits with. `answers` is what was chosen, by
    /// question, when the call asks questions.
    func answer(_ approval: Approval, allow: Bool, answers: [String: String] = [:]) {
        guard let thread = approvalThread(approval) else { return }
        let answer: JSON = ["type": "answer", "thread_id": thread.id, "approval_id": approval.id, "allow": allow, "answers": answers]
        request(thread.serverID, answer)
        questionAnswers[approval.id] = nil
    }

    /// The thread that waits with the approval: the side chat's that shows it, or the open one.
    func approvalThread(_ approval: Approval) -> ThreadInfo? {
        let ofSideChat = sideChat.flatMap { $0.activity.approvals.contains { $0.id == approval.id } ? anyThread($0.threadID) : nil }
        guard let thread = ofSideChat ?? selectedThread, !onRemovedServer(thread) else { return nil }
        return thread
    }

    /// Tells the core what the user did to a node of a program in the thread's transcript.
    func programEvent(threadID: String, rowID: String, node: String, event: JSON) {
        core.send("ui", ["thread_id": threadID, "row_id": rowID, "node": node, "event": event])
    }

    /// Answers a program that asked to run a command.
    func answer(_ confirm: ProgramConfirm, allow: Bool) {
        if programConfirm?.id == confirm.id { programConfirm = nil }
        guard answeredConfirms.insert(confirm.id).inserted else { return }
        core.send("ui_confirm", ["thread_id": confirm.threadID, "row_id": confirm.rowID, "call_id": confirm.callID, "allow": allow])
    }

    /// The question went away: unless it was answered as it closed, the command doesn't run.
    func closeProgramConfirm() {
        guard let confirm = programConfirm else { return }
        programConfirm = nil
        DispatchQueue.main.async { [weak self] in self?.answer(confirm, allow: false) }
    }

    /// Gives the agent a queued message now, in the turn that runs.
    func sendNow(queued messageID: String, in threadID: String? = nil) {
        guard let thread = threadID.flatMap(anyThread) ?? selectedThread, !onRemovedServer(thread) else { return }
        request(thread.serverID, ["type": "send_queued", "thread_id": thread.id, "message_id": messageID])
    }

    /// Takes a queued message back into the composer of its thread, after what is written there.
    func takeBack(queued messageID: String, in threadID: String? = nil) {
        let queued = threadID != nil && threadID == sideChat?.threadID ? sideChat?.activity.queued ?? [] : activity.queued
        guard let thread = threadID.flatMap(anyThread) ?? selectedThread, !onRemovedServer(thread),
              let message = queued.first(where: { $0.id == messageID }) else {
            return
        }
        let key = thread.id
        request(thread.serverID, ["type": "cancel_queued", "thread_id": thread.id, "message_id": messageID], done: { [weak self] in
            guard let self else { return }
            let back = message.attachments.map { Attachment(path: $0, shown: message.media[$0], serverID: thread.serverID) }
            let text = AttachmentMarks.after(self.attachmentNames(key), in: message.text, files: back.map(\.markedName))
            let written = [self.drafts[key] ?? "", text].filter { !$0.isEmpty }
            self.setText(written.joined(separator: "\n\n"), for: key)
            let attached = (self.attachmentsByKey[key] ?? []) + back
            self.attachmentsByKey[key] = attached.isEmpty ? nil : attached
            if let runsWith = message.runsWith, let thread = self.anyThread(key) { self.pick(runsWith, for: thread) }
            if let sideChat = self.sideChat, sideChat.threadID == key { return self.focusComposer(.sideChat(sideChat)) }
            guard self.selectedThread?.id == key else { return }
            self.focusComposer()
        })
    }

    func rename(_ thread: ThreadInfo, to title: String) {
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title != thread.title else { return }
        update(thread, ["title": title]) { $0.title = title }
    }

    /// Hides the thread at once, and deletes it on its server once the offer to undo it goes.
    func delete(_ thread: ThreadInfo) {
        guard deletions[thread.id] == nil else { return }
        endUndo()
        let wasOpen = selection == .thread(thread.id)
        leave([thread])
        setThread(nil, id: thread.id)
        deletions[thread.id] = thread.serverID
        deletedThreads[thread.id] = thread
        showUndo(UndoNotice(kind: .delete(wasOpen: wasOpen), threadIDs: [thread.id], text: "Deleted"))
    }

    /// Hides the bot at once, and deletes it with its chat and its home folder on its server once
    /// the offer to undo it goes.
    func deleteBot(_ bot: BotInfo) {
        guard botDeletions[bot.id] == nil else { return }
        endUndo()
        let wasOpen = selection == .thread(bot.chatID)
        if editingBotID == bot.id { editingBotID = nil }
        leave([bot.chat])
        botDeletions[bot.id] = bot.serverID
        deletedBots[bot.id] = bots[bot.id] ?? bot
        hideBot(bot.id)
        showUndo(UndoNotice(kind: .deleteBot(bot.id, wasOpen: wasOpen), threadIDs: [bot.chatID], text: "Deleted"))
    }

    /// Hides the group chat at once, and deletes it on its server once the offer to undo it goes.
    /// Its bots stay.
    func deleteGroup(_ group: GroupInfo) {
        guard groupDeletions[group.id] == nil else { return }
        endUndo()
        let wasOpen = selection == .thread(group.chatID)
        if editingGroupID == group.id { editingGroupID = nil }
        leave([group.chat])
        groupDeletions[group.id] = group.serverID
        deletedGroups[group.id] = groups[group.id] ?? group
        hideGroup(group.id)
        showUndo(UndoNotice(kind: .deleteGroup(group.id, wasOpen: wasOpen), threadIDs: [group.chatID], text: "Deleted"))
    }

    /// Deletes the threads, bots and group chats whose offer to undo it has gone on their servers,
    /// once they are connected.
    private func sendDeletions() {
        sendDeletions(deletions, { ["type": "delete", "thread_id": $0] }, restore: { [weak self] in self?.restoreDeleted($0) })
        sendDeletions(botDeletions, { ["type": "delete_bot", "bot_id": $0] }, restore: { [weak self] in self?.restoreDeletedBot($0) })
        sendDeletions(groupDeletions, { ["type": "delete_group", "group_id": $0] }, restore: { [weak self] in self?.restoreDeletedGroup($0) })
    }

    private func sendDeletions(_ pending: [String: String], _ deletion: (String) -> JSON, restore: @escaping (String) -> Void) {
        let offered = offeredDeletions
        for (id, serverID) in pending where !offered.contains(id) && !sendingDeletions.contains(id) && deletesNow(on: serverID) {
            sendingDeletions.insert(id)
            request(serverID, deletion(id), done: { [weak self] in
                self?.sendingDeletions.remove(id)
            }, failed: { [weak self] in
                self?.sendingDeletions.remove(id)
                restore(id)
            })
        }
    }

    /// Whether a deletion on the server can go now: it is connected, or for a removed server's
    /// thread, one that keeps a copy of it may be.
    private func deletesNow(on serverID: String) -> Bool {
        guard isRemoved(serverID) else { return server(serverID)?.state == .connected }
        return servers.contains { $0.state == .connected }
    }

    private var offeredDeletions: [String] {
        switch undo?.kind {
        case .delete: undo?.threadIDs ?? []
        case .deleteBot(let id, _), .deleteGroup(let id, _): [id]
        default: []
        }
    }

    private func restoreDeleted(_ id: String) {
        deletions[id] = nil
        guard let thread = deletedThreads.removeValue(forKey: id) else { return }
        setThread(thread, id: id)
    }

    private func restoreDeletedBot(_ id: String) {
        botDeletions[id] = nil
        guard let bot = deletedBots.removeValue(forKey: id) else { return }
        setBot(bot)
    }

    private func restoreDeletedGroup(_ id: String) {
        groupDeletions[id] = nil
        guard let group = deletedGroups.removeValue(forKey: id) else { return }
        setGroup(group)
    }

    /// Keeps the time left of the offer to undo a deletion, for it to go on from there after a
    /// restart.
    func saveDeletionOffer() {
        guard let notice = undo, case .delete(let wasOpen) = notice.kind else {
            return defaults.removeObject(forKey: "deletionOffer")
        }
        let left = undoHeld ? AppStore.undoFor : max(0, undoEndsAt.timeIntervalSinceNow)
        defaults.set(["threads": notice.threadIDs, "wasOpen": wasOpen, "left": left], forKey: "deletionOffer")
    }

    private func resumeDeletionOffer() {
        guard let saved = defaults.dictionary(forKey: "deletionOffer") else { return }
        let threadIDs = (saved["threads"] as? [String] ?? []).filter { deletions[$0] != nil }
        guard !threadIDs.isEmpty else { return saveDeletionOffer() }
        let notice = UndoNotice(kind: .delete(wasOpen: saved["wasOpen"] as? Bool ?? false), threadIDs: threadIDs, text: "Deleted")
        showUndo(notice, for: saved["left"] as? Double ?? AppStore.undoFor)
    }

    /// Has the thread or the draft work with `model` under `account`. A thread that moves to an
    /// account without its session goes on in a new one, which is told what was said.
    func setModel(_ model: ModelInfo, account: AgentAccount, in scope: ComposerScope = .main) {
        let label = composerContext(scope)?.label
        let id = (model.contexts.first { $0.label == label } ?? model.context(nil))?.model ?? model.id
        guard let thread = composerThread(scope) else {
            updateDraft {
                $0.model = id
                $0.agentAccount = account.id
            }
            return
        }
        let effort = thread.next.effort.flatMap { model.efforts.contains($0) ? $0 : nil }
        pick(RunSettings(agent: model.agent, account: account.id, model: id, effort: effort), for: thread, in: scope)
    }

    /// Has the user's next message to the thread run with `settings`: until it is sent, the thread
    /// goes on as it was. A side chat that hasn't started starts with them.
    private func pick(_ settings: RunSettings, for thread: ThreadInfo, in scope: ComposerScope = .main) {
        if let sideChat = scope.sideChat, anyThread(sideChat.threadID) == nil {
            sideChat.settings.agent = settings.agent
            sideChat.settings.agentAccount = settings.account
            sideChat.settings.model = settings.model
            sideChat.settings.effort = settings.effort
            return
        }
        guard !onRemovedServer(thread) else { return }
        var picked = thread
        picked.pick = settings == thread.runs ? nil : ThreadPick(settings: settings, switchesTo: thread.pick?.switchesTo)
        setThread(picked, id: thread.id)
        core.send("pick_settings", ["server_id": thread.serverID, "thread_id": thread.id, "settings": settings.json]) { [weak self] result in
            guard let self, case .failure(let error) = result else { return }
            self.setThread(thread, id: thread.id)
            self.alert(error)
        }
    }

    /// Adds an account of an agent on the server, or changes one. `done` says whether it was kept.
    func saveAgentAccount(_ account: AgentAccount, on server: Server, done: @escaping (Bool) -> Void) {
        request(server.id, ["type": "save_agent_account", "account": account.json], done: { done(true) }, failed: { done(false) })
    }

    /// Removes an account. Its threads go on with the agent's default account.
    func removeAgentAccount(_ account: AgentAccount, on server: Server) {
        request(server.id, ["type": "remove_agent_account", "id": account.id])
    }

    /// Makes the account the one its agent's new threads start with.
    func makeAgentAccountDefault(_ account: AgentAccount, on server: Server) {
        request(server.id, ["type": "make_agent_account_default", "id": account.id])
    }

    /// Has the thread or the draft run its model with the context window.
    func setContext(_ context: ModelContext, in scope: ComposerScope = .main) {
        guard let thread = composerThread(scope) else {
            updateDraft { $0.model = context.model }
            return
        }
        var settings = thread.next
        settings.model = context.model
        pick(settings, for: thread, in: scope)
    }

    func setEffort(_ effort: String, in scope: ComposerScope = .main) {
        guard let thread = composerThread(scope) else {
            updateDraft { $0.effort = effort }
            return
        }
        var settings = thread.next
        settings.effort = effort.isEmpty ? nil : effort
        pick(settings, for: thread, in: scope)
    }

    func setAccess(_ access: Access, in scope: ComposerScope = .main) {
        guard let thread = composerThread(scope) else {
            updateDraft { $0.access = access }
            return
        }
        update(thread, ["access": access.rawValue], in: scope) { $0.access = access }
    }

    /// Changes the composer's thread: a side chat that hasn't started keeps the change until its first message.
    private func update(_ thread: ThreadInfo, _ change: JSON, in scope: ComposerScope, locally: (inout ThreadInfo) -> Void) {
        guard let sideChat = scope.sideChat, anyThread(sideChat.threadID) == nil else { return update(thread, change, locally: locally) }
        locally(&sideChat.settings)
    }

    /// Archives threads or brings them back. A thread that is working or monitoring can't be
    /// archived.
    func setArchived(_ ids: [String], archived: Bool) {
        let changed = ids.compactMap { anyThread($0) }.filter {
            botIDsByChat[$0.id] == nil && $0.isArchived != archived && !(archived && $0.unfinished) && !onRemovedServer($0)
        }
        guard !changed.isEmpty else { return }
        let wasOpen = changed.contains { selection == .thread($0.id) }
        if archived { leave(changed) }
        let now = Date().timeIntervalSince1970
        for thread in changed {
            update(thread, ["done": archived]) {
                $0.archivedAt = archived ? now : nil
                $0.snoozedUntil = nil
                $0.section = archived ? .archived : $0.awakeSection
            }
        }
        guard archived else { return endUndo() }
        showUndo(UndoNotice(kind: .archive(wasOpen: wasOpen), threadIDs: changed.map(\.id), text: changed.count == 1 ? "Archived" : "Archived \(changed.count) threads"))
    }

    /// Snoozes threads until a choice a menu offered, timed from now.
    func snooze(_ ids: [String], choice: SnoozeChoice, fromSidebar: Bool = false) {
        guard let until = Snooze.until(choice) else { return }
        snooze(ids, until: until, fromSidebar: fromSidebar)
    }

    /// Snoozes threads until `until`, out of the sidebar's way until then.
    func snooze(_ ids: [String], until: Double, fromSidebar: Bool = false) {
        let changed = ids.compactMap { anyThread($0) }.filter { snoozes($0) }
        guard !changed.isEmpty else { return }
        if fromSidebar { leave(changed) }
        for thread in changed {
            update(thread, ["snoozed_until": until]) {
                $0.snoozedUntil = until
                $0.archivedAt = nil
                $0.section = .snoozed
            }
        }
        let text = changed.count == 1 ? "Snoozed" : "Snoozed \(changed.count) threads"
        showUndo(UndoNotice(kind: .snooze, threadIDs: changed.map(\.id), text: text))
    }

    /// Brings snoozed threads back among the active ones.
    func wake(_ ids: [String]) {
        let now = Date().timeIntervalSince1970
        for thread in ids.compactMap({ anyThread($0) }) where thread.section == .snoozed && !onRemovedServer(thread) {
            update(thread, ["snoozed_until": 0]) {
                $0.snoozedUntil = nil
                $0.position = now
                $0.section = $0.awakeSection
            }
        }
    }

    func snoozes(_ thread: ThreadInfo) -> Bool {
        botIDsByChat[thread.id] == nil && !onRemovedServer(thread) && !thread.deleting && server(thread.serverID)?.snoozes == true
    }

    /// Leaves the open thread when it is put away, for the next bot, active or working thread the sidebar
    /// lists.
    func leave(_ threads: [ThreadInfo]) {
        guard case .thread(let open) = selection, threads.contains(where: { $0.id == open }) else { return }
        let listed = listedBots + listedActive + listedWorking
        let position = listed.firstIndex { $0.id == open } ?? 0
        let remaining = listed.filter { thread in !threads.contains { $0.id == thread.id } }
        let next = remaining.isEmpty ? nil : remaining[min(position, remaining.count - 1)]
        if let next { select(.thread(next.id)) } else { openEmptyDraft() }
    }

    /// Has the agent of the open thread go on with what it was doing when it was interrupted.
    func continueThread() {
        guard let thread = selectedThread, !onRemovedServer(thread) else { return }
        request(thread.serverID, ["type": "continue", "thread_id": thread.id])
    }

    /// Opens the sheet that signs the agent's account in again, for the thread whose error asked.
    func signInAgain(_ accountID: String, for threadID: String) {
        let account = threads[threadID].flatMap { server($0.serverID) }?.agentAccounts.first { $0.id == accountID }
        guard account?.gateway != true else { return openSettings(.agentGateway) }
        signingInThread = ThreadSignIn(threadID: threadID, accountID: accountID)
    }

    /// Whether the open thread goes on by itself once its usage limit resets.
    func setContinues(_ on: Bool) {
        guard let thread = selectedThread, case .limit(let resetsAt, _) = thread.interruption else { return }
        update(thread, ["continues": on]) { $0.interruption = .limit(resetsAt: resetsAt, continues: on) }
    }

    /// The limit resets of the account the thread works on, when it holds some.
    func resets(of thread: ThreadInfo) -> LimitResets? {
        server(thread.serverID)?.accountResets[thread.agentAccount]
    }

    /// Uses one of an account's limit resets. The threads its limit stopped stop waiting: those to
    /// continue at its reset continue.
    func useLimitReset(_ option: LimitResets.Option, of resets: LimitResets, done: (() -> Void)? = nil) {
        let key = "\(resets.target)"
        guard !usingResets.contains(key) else { return }
        usingResets.insert(key)
        core.send("use_limit_reset", ["target": resets.target.json, "reset": option.id]) { [weak self] result in
            self?.usingResets.remove(key)
            switch result {
            case .success: done?()
            case .failure(let error): self?.alert(error)
            }
        }
    }

    /// Whether a reset of these is being used.
    func usingReset(of resets: LimitResets) -> Bool {
        usingResets.contains("\(resets.target)")
    }

    func toggleArchived() {
        if let bot = selectedBot { return bot.isAsleep ? wake(bot) : sleep(bot, fromSidebar: true) }
        if let group = selectedGroup { return group.isAsleep ? wake(group) : sleep(group, fromSidebar: true) }
        guard let thread = selectedThread, !onRemovedServer(thread), !thread.deleting else { return }
        setArchived([thread.id], archived: !thread.isArchived)
    }

    /// Whether the user can move the thread among the others of its list: the active or the
    /// working ones.
    func moves(_ thread: ThreadInfo) -> Bool {
        guard let list = movableList(of: thread), list.count > 1 else { return false }
        return !onRemovedServer(thread) && server(thread.serverID)?.movesThreads == true
    }

    /// The list the thread moves among in the sidebar: the Bots shelf for an awake bot's or group
    /// chat's chat, else its section.
    func movesAmong(_ thread: ThreadInfo) -> String {
        thread.section == .active && isChat(thread.id) ? "bots" : thread.section.rawValue
    }

    private func movableList(of thread: ThreadInfo) -> [ThreadInfo]? {
        switch thread.section {
        case .active: isChat(thread.id) ? listedBots : listedActive
        case .working: listedWorking
        case .snoozed, .archived, .sleeping: nil
        }
    }

    /// Puts the thread where `index` is among the sidebar's rows without it: `rows` is the
    /// thread of each that is in its list, or `nil` for a row that isn't one.
    func move(_ thread: ThreadInfo, to index: Int, among rows: [ThreadInfo?]) {
        let others = rows.filter { $0?.id != thread.id }
        let neighbour = { (at: Int) -> ThreadInfo? in others.indices.contains(at) ? others[at] : nil }
        move(thread, under: neighbour(index - 1), over: neighbour(index))
    }

    /// Puts the thread between two of its list in the sidebar, or at the top or the bottom when
    /// one of them is missing. Its position is kept on its server.
    private func move(_ thread: ThreadInfo, under above: ThreadInfo?, over below: ThreadInfo?) {
        guard moves(thread) else { return }
        let position: Double
        switch (above, below) {
        case (nil, nil): return
        case (nil, let below?): position = max(Date().timeIntervalSince1970, below.listedAt + 1)
        case (let above?, nil): position = above.listedAt - 1
        case (let above?, let below?): position = (above.listedAt + below.listedAt) / 2
        }
        guard position != thread.listedAt else { return }
        if let bot = bot(ofChat: thread.id) {
            return updateBot(bot, [thread.section == .working ? "working_position" : "position": position])
        }
        if let group = group(ofChat: thread.id) {
            return updateGroup(group, [thread.section == .working ? "working_position" : "position": position])
        }
        guard thread.section == .working else {
            update(thread, ["position": position]) { $0.position = position }
            return
        }
        update(thread, ["working_position": position]) { $0.workingPosition = position }
    }

    private static let undoFor: TimeInterval = 10

    func showUndo(_ notice: UndoNotice, for time: TimeInterval = AppStore.undoFor) {
        endUndo()
        undo = notice
        typedSinceUndo = false
        scheduleUndoDismissal(after: time)
    }

    /// Whether ⌘Z undoes what the offer says: until something is typed, even from a field.
    var undoTakesKeys: Bool { undo != nil && !typedSinceUndo }

    /// Keeps the offer to undo while the pointer is on it, and gives it its full time again once
    /// the pointer leaves.
    func holdUndo(_ held: Bool) {
        undoHeld = held
        scheduleUndoDismissal()
    }

    private func scheduleUndoDismissal(after time: TimeInterval = AppStore.undoFor) {
        undoTimer?.invalidate()
        undoEndsAt = Date(timeIntervalSinceNow: time)
        saveDeletionOffer()
        guard undo != nil, !undoHeld else { return }
        undoTimer = Timer.scheduledTimer(withTimeInterval: time, repeats: false) { [weak self] _ in self?.endUndo() }
    }

    /// Takes the offer away and carries out what it held back.
    func endUndo() {
        guard let notice = undo else { return }
        undo = nil
        saveDeletionOffer()
        switch notice.kind {
        case .archive, .snooze, .rest: break
        case .discard(let draft, _, _): forget(draft)
        case .delete, .deleteBot, .deleteGroup: sendDeletions()
        }
    }

    func performUndo() {
        guard let notice = undo else { return }
        undo = nil
        saveDeletionOffer()
        switch notice.kind {
        case .archive(let wasOpen):
            setArchived(notice.threadIDs, archived: false)
            if wasOpen, let id = notice.threadIDs.first, anyThread(id) != nil { select(.thread(id)) }
        case .snooze: wake(notice.threadIDs)
        case .rest:
            for id in notice.threadIDs {
                if let bot = bot(ofChat: id) { wake(bot, keepPlace: true) } else if let group = group(ofChat: id) { wake(group, keepPlace: true) }
            }
        case .discard(let draft, let index, let wasOpen):
            threadDrafts.insert(draft, at: min(index, threadDrafts.count))
            saveThreadDrafts()
            if wasOpen { select(.draft(draft.id)) }
        case .delete(let wasOpen):
            notice.threadIDs.forEach(restoreDeleted)
            if wasOpen, let id = notice.threadIDs.first, anyThread(id) != nil { select(.thread(id)) }
        case .deleteBot(let id, let wasOpen):
            restoreDeletedBot(id)
            if wasOpen, let bot = bots[id] { select(.thread(bot.chatID)) }
        case .deleteGroup(let id, let wasOpen):
            restoreDeletedGroup(id)
            if wasOpen, let group = groups[id] { select(.thread(group.chatID)) }
        }
    }

    /// Changes a thread on its server, and here at once so the client doesn't wait for the answer.
    private func update(_ thread: ThreadInfo, _ change: JSON, locally: (inout ThreadInfo) -> Void) {
        guard !onRemovedServer(thread) else { return }
        var changed = thread
        locally(&changed)
        setThread(changed, id: thread.id)
        request(thread.serverID, ["type": "update", "thread_id": thread.id, "change": change], failed: { [weak self] in
            self?.setThread(thread, id: thread.id)
        })
    }

    func request(_ serverID: String, _ request: JSON, done: (() -> Void)? = nil, failed: (() -> Void)? = nil) {
        core.send("request", ["server_id": serverID, "request": request]) { [weak self] result in
            switch result {
            case .success: done?()
            case .failure(let error):
                failed?()
                self?.alert(error)
            }
        }
    }

    // MARK: Attachments

    /// Adds the files to what is being written and starts sending them to its server, so they
    /// are there when the message is sent.
    func attach(_ urls: [URL], in scope: ComposerScope = .main) {
        guard let server = composerServer(scope), !server.removed else { return }
        let key = composerKey(scope)
        for url in urls where url.isFileURL {
            if let attached = attachments(scope).first(where: { $0.file == url }) {
                addMark(attached.id, to: key)
                continue
            }
            let attachment = Attachment(file: url, serverID: server.id)
            attachmentsByKey[key, default: []].append(attachment)
            addMark(attachment.id, to: key)
            upload(attachment.id)
        }
        focusComposer(scope)
    }

    /// Puts an image marked up in the viewer in the composer, in the place of the attachment it was
    /// or after the others, and its pins' notes in the message, in the place of those it had.
    func attachMarkup(_ result: MarkupResult, replacing id: String?) {
        guard let server = composerServer, !server.removed else { return }
        let key = draftKey
        var attachment = Attachment(file: result.file, serverID: server.id)
        attachment.markup = result.saved
        let replaced = id.flatMap { id in attachments.firstIndex { $0.id == id } }
        let earlier = replaced.flatMap { attachments[$0].markup?.notes }
        if let replaced {
            // It is called as the one it replaces, whose marks point at it now.
            cancelUpload(attachments[replaced])
            attachmentsByKey[key]?[replaced] = attachment
        } else {
            attachmentsByKey[key, default: []].append(attachment)
            addMark(attachment.id, to: key)
        }
        upload(attachment.id)
        draft = MarkupSession.placingNotes(result.notes, over: earlier, in: draft)
        composerFocus += 1
    }

    /// Shows a picked photo or video at once, before the photo library has written its file.
    func prepareAttachment(in scope: ComposerScope = .main, video: Bool) -> String? {
        guard let server = composerServer(scope), !server.removed else { return nil }
        let key = composerKey(scope)
        let attachment = Attachment(preparing: video, serverID: server.id)
        attachmentsByKey[key, default: []].append(attachment)
        addMark(attachment.id, to: key)
        focusComposer(scope)
        return attachment.id
    }

    /// Starts sending a prepared file, or drops its tile when the photo library couldn't write it.
    func prepared(_ id: String, file: URL?) {
        guard let file else { return removeAttachment(id) }
        var found = false
        changeAttachment(id) {
            $0.prepared(file)
            found = true
        }
        guard found else {
            try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
            return
        }
        upload(id)
    }

    /// The names of the files attached to what is written under the key, by which its marks count them.
    func attachmentNames(_ key: String) -> [String] {
        (attachmentsByKey[key] ?? []).map(\.markedName)
    }

    /// Has the file marked in what is written with it. A message with nothing written has no place to mark.
    private func addMark(_ id: String, to key: String) {
        let written = AttachmentMarks.plain(drafts[key] ?? "", files: attachmentNames(key))
        guard !written.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        addedMarks.insert(id)
    }

    /// Whether the composer has marks to put in. One that writes an answer to a question has none: they
    /// wait for its message.
    func hasAddedMarks(_ scope: ComposerScope) -> Bool {
        !addedMarks.isEmpty && asking(scope) == nil && attachments(scope).contains { addedMarks.contains($0.id) }
    }

    /// The marks the composer is to put in, once.
    func takeAddedMarks(_ scope: ComposerScope) -> [FileMark] {
        guard hasAddedMarks(scope) else { return [] }
        let marks = AttachmentMarks.of(attachmentNames(composerKey(scope)))
        let added = zip(attachments(scope), marks).filter { attachment, _ in addedMarks.contains(attachment.id) }
        for (attachment, _) in added { addedMarks.remove(attachment.id) }
        return added.map { $0.1 }
    }

    private func cancelUpload(_ attachment: Attachment) {
        guard case .uploading = attachment.state else { return }
        core.send("cancel_upload", ["key": attachment.id])
    }

    /// Takes the attachment out of the composer it is in, and its marks out of the text, where the
    /// others count anew.
    func removeAttachment(_ id: String) {
        for (key, attached) in attachmentsByKey {
            guard let index = attached.firstIndex(where: { $0.id == id }) else { continue }
            cancelUpload(attached[index])
            addedMarks.remove(id)
            let written = drafts[key] ?? ""
            let left = AttachmentMarks.without(index, in: written, files: attachmentNames(key))
            attachmentsByKey[key] = attached.count == 1 ? nil : attached.filter { $0.id != id }
            if left != written { setText(left, for: key) }
            return
        }
    }

    func retryAttachment(_ id: String) {
        upload(id)
    }

    private func changeAttachment(_ id: String, _ change: (inout Attachment) -> Void) {
        for (key, attached) in attachmentsByKey {
            guard let index = attached.firstIndex(where: { $0.id == id }) else { continue }
            change(&attachmentsByKey[key]![index])
            return
        }
    }

    private func upload(_ id: String) {
        guard let attachment = attachmentsByKey.values.joined().first(where: { $0.id == id }), let file = attachment.file else { return }
        let serverID = attachment.serverID
        changeAttachment(id) { $0.state = .uploading(0) }
        core.send("upload", ["server_id": serverID, "key": id, "file": file.path]) { [weak self] result in
            guard let self else { return }
            switch result {
            case .failure(let error):
                self.changeAttachment(id) { attachment in
                    // An upload that was stopped to go to another server is on its way there.
                    guard attachment.serverID == serverID else { return }
                    attachment.state = .failed(error.message)
                }
            case .success(let value):
                let (path, media) = (value.string("path"), value.optionalString("media"))
                self.changeAttachment(id) {
                    $0.path = path
                    $0.media = media
                }
                guard attachment.video, media != nil else { return self.changeAttachment(id) { $0.state = .ready } }
                self.uploadPoster(of: id, file: file, path: path, serverID: serverID)
            }
        }
    }

    /// Sends the first frame of a video after it, which stands for it wherever it isn't played.
    /// A video without one is sent all the same.
    private func uploadPoster(of id: String, file: URL, path: String, serverID: String) {
        let ready = { [weak self] (poster: String?) in
            self?.changeAttachment(id) { attachment in
                guard attachment.path == path else { return }
                attachment.poster = poster
                attachment.state = .ready
            }
            return
        }
        Pictures.firstFrame(file, id: "poster:\(id)", maxPixels: 1280) { [weak self] image in
            guard let self, let image else { return ready(nil) }
            DispatchQueue.global(qos: .userInitiated).async {
                let poster = Pictures.writeJPEG(image)
                DispatchQueue.main.async {
                    guard let poster else { return ready(nil) }
                    let upload: JSON = ["server_id": serverID, "key": "\(id).poster", "file": poster.path, "poster_of": path]
                    self.core.send("upload", upload) { result in
                        try? FileManager.default.removeItem(at: poster)
                        guard case .success(let value) = result else { return ready(nil) }
                        ready(value.optionalString("media"))
                    }
                }
            }
        }
    }

    /// Sends the open draft's files again when its project is on another server than they are.
    private func uploadToComposerServer() {
        guard let server = composerServer else { return }
        upload(attachments, to: server.id)
    }

    /// Sends the files again that are on another server than `serverID`.
    private func upload(_ attachments: [Attachment], to serverID: String) {
        for attachment in attachments where attachment.serverID != serverID {
            guard attachment.state != .preparing else {
                changeAttachment(attachment.id) { $0.serverID = serverID }
                continue
            }
            guard attachment.file != nil else { continue }
            core.send("cancel_upload", ["key": attachment.id])
            changeAttachment(attachment.id) {
                $0.serverID = serverID
                $0.path = nil
                $0.media = nil
                $0.poster = nil
            }
            upload(attachment.id)
        }
    }

    // MARK: Viewer

    func view(_ media: [ViewedMedia], at index: Int) {
        guard media.indices.contains(index) else { return }
        show(Viewing(items: media, index: index))
    }

    /// Opens an image or a video at once among `media`, and goes on among all of the thread's
    /// images and videos once the core has loaded those around it.
    func view(_ media: [ViewedMedia], at index: Int, among threadID: String) {
        guard media.indices.contains(index) else { return }
        show(Viewing(items: media, index: index, threadID: threadID))
        viewerMedia = nil
        loadAroundViewed(again: true)
    }

    /// Opens the thread's image or video among all of them, in the Media tab's order.
    func view(threadMedia threadID: String, _ id: GalleryMedia.ID) {
        guard let viewing = threadMedia[threadID].flatMap({ Viewing(id, in: $0, of: threadID) }) else { return }
        show(viewing)
        loadAroundViewed()
    }

    private func show(_ shown: Viewing) {
        viewing = shown
        opensViewer?()
    }

    /// Takes what the core has loaded of the thread the viewer goes through, and closes it once the
    /// thread shows none.
    func viewerTake(_ media: ThreadMedia?, from list: ThreadMedia.List, of threadID: String) {
        guard let media, let viewing, viewing.threadID == threadID, viewing.list ?? .viewer == list else { return }
        guard media.count > 0 || viewing.list == nil else { return closeViewer() }
        self.viewing?.take(media, from: list)
        loadAroundViewed()
    }

    /// Shows the image or video before or after the one that is shown, around the ends.
    @discardableResult
    func viewNext(_ step: Int) -> Bool {
        guard viewing?.go(step) == true else { return false }
        loadAroundViewed()
        return true
    }

    /// Has the core load more before the viewer comes to the last of those loaded.
    private func loadAroundViewed(again: Bool = false) {
        guard let viewing, let threadID = viewing.threadID, let item = viewing.item, let shownIn = item.shownIn else { return }
        let (few, page) = (10, 30)
        let left = viewing.left
        guard again || left.older < few && viewing.older > 0 || left.newer < few && viewing.newer > 0 else { return }
        if viewing.list == .tab { return listMedia(threadID, count: viewing.items.count + page) }
        guard case .media(let media) = item.source else { return }
        core.send("view_media", ["thread_id": threadID, "item": shownIn.item, "media": media, "again": again])
    }

    func closeViewer() {
        viewing = nil
        composerFocus += 1
    }

    func expand(_ page: ExpandedPage) {
        expandedPage?.close()
        expandedPage = page
    }

    func closeExpandedPage() {
        guard let page = expandedPage else { return }
        expandedPage = nil
        page.close()
        composerFocus += 1
    }

    /// Attaches what was dropped on the window: files, and images that aren't files yet.
    func attach(dropped providers: [NSItemProvider]) {
        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                _ = provider.loadObject(ofClass: URL.self) { url, _ in
                    guard let url else { return }
                    DispatchQueue.main.async { self.attach([url]) }
                }
                continue
            }
            guard let type = ImageFiles.attachable.first(where: { provider.hasItemConformingToTypeIdentifier($0.identifier) }) else { continue }
            provider.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in
                guard let data, let file = ImageFiles.saveForAttaching(data, type: type) else { return }
                DispatchQueue.main.async { self.attach([file]) }
            }
        }
    }
}

extension Activity {
    /// What is shown between sending a first message and the server saying the turn runs.
    static var starting: Activity {
        var activity = Activity()
        activity.running = true
        activity.startedAt = Date().timeIntervalSince1970
        return activity
    }

    /// The agent at work on a message sent to it, until its server says how it is. Nil when it
    /// works already or can't be reached.
    var startedBySending: Activity? {
        guard !running, !outOfReach else { return nil }
        var started = self
        started.running = true
        started.startedAt = Date().timeIntervalSince1970
        return started
    }

    /// The message that started the agent is taken back: it rests again, unless its server said how it is since.
    mutating func rest(ifStill started: Activity?) {
        guard self == started else { return }
        running = false
        startedAt = nil
    }
}

/// Shows the browser sheet for signing in and reports the address it was sent back to.
final class SignInSession: NSObject, ASWebAuthenticationPresentationContextProviding {
    private var session: ASWebAuthenticationSession?

    func start(url: URL, done: @escaping (URL?) -> Void) {
        let session = ASWebAuthenticationSession(url: url, callbackURLScheme: "motile") { callback, _ in
            DispatchQueue.main.async { done(callback) }
        }
        session.presentationContextProvider = self
        self.session = session
        if !session.start() {
            done(nil)
        }
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        #if os(macOS)
        NSApp.keyWindow ?? NSApp.windows.first ?? ASPresentationAnchor()
        #else
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.flatMap(\.windows).first(where: \.isKeyWindow) ?? scenes.first.map { ASPresentationAnchor(windowScene: $0) } ?? ASPresentationAnchor()
        #endif
    }
}
