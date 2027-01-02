import Foundation
import MotileShared
import UniformTypeIdentifiers

// What the core sends, read from its JSON. The shapes are defined in crates/core/src/api.rs and
// crates/protocol/src/wire.rs.

typealias JSON = [String: Any]

extension Dictionary where Key == String, Value == Any {
    func string(_ key: String) -> String { self[key] as? String ?? "" }
    func optionalString(_ key: String) -> String? { self[key] as? String }
    func bool(_ key: String) -> Bool { self[key] as? Bool ?? false }
    func int(_ key: String) -> Int { (self[key] as? NSNumber)?.intValue ?? 0 }
    func double(_ key: String) -> Double { (self[key] as? NSNumber)?.doubleValue ?? 0 }
    func optionalDouble(_ key: String) -> Double? { (self[key] as? NSNumber)?.doubleValue }
    func object(_ key: String) -> JSON? { self[key] as? JSON }
    func objects(_ key: String) -> [JSON] { self[key] as? [JSON] ?? [] }
    func strings(_ key: String) -> [String] { self[key] as? [String] ?? [] }
}

struct Account: Equatable {
    var signedIn = false
    var email = ""
    var name: String?
    var picture: URL?
    var deviceKey = ""
    var authURL = ""
    var error: String?
    /// The account's own iroh relay, which its devices use in place of Motile's.
    var relay: String?

    init() {}

    init(json: JSON) {
        signedIn = json.bool("signed_in")
        let user = json.object("user")
        email = user?.string("email") ?? ""
        name = user?.optionalString("name")
        picture = user?.optionalString("picture").flatMap(URL.init(string:))
        deviceKey = json.string("device_key")
        authURL = json.string("auth_url")
        error = json.optionalString("error")
        relay = json.optionalString("relay")
    }
}

enum Agent: String, CaseIterable {
    case claude, codex, antigravity, opencode

    /// The agents the gateway holds accounts of. Google allows Antigravity only through its own
    /// sign-in on the server, and OpenCode signs in to providers of its own.
    static let gatewayCases: [Agent] = [.claude, .codex]

    var name: String {
        switch self {
        case .claude: "Claude Code"
        case .codex: "Codex"
        case .antigravity: "Antigravity"
        case .opencode: "OpenCode"
        }
    }
}

/// What a server's writer writes.
enum WriterPurpose: String {
    case text, dictation, ask
}

/// The model and effort a server's writer runs, each automatic when nil.
struct WriterPick: Equatable {
    let model: String?
    let effort: String?

    init(model: String?, effort: String?) {
        self.model = model
        self.effort = effort
    }

    init(json: JSON) {
        model = json.optionalString("model")
        effort = json.optionalString("effort")
    }
}

struct ModelInfo: Equatable, Identifiable {
    let id: String
    let name: String
    /// The name without its maker, for the model picker.
    let shortName: String
    let agent: Agent
    /// The account whose agent lists it. Empty from a server that lists models for an agent as a whole.
    let account: String
    let efforts: [String]
    /// The effort the agent runs it at when the thread doesn't pick one. Missing when the server
    /// couldn't learn it.
    let defaultEffort: String?
    /// The context windows it runs with, the smallest first. Empty when it has one.
    let contexts: [ModelContext]
    /// Who serves it, by name, for an agent that runs the models of several providers: OpenCode.
    let provider: String?

    init(json: JSON, shortNames: JSON?) {
        id = json.string("id")
        name = json.string("name")
        shortName = shortNames?.optionalString(id) ?? name
        agent = Agent(rawValue: json.string("agent")) ?? .claude
        account = json.string("account")
        efforts = json.strings("efforts")
        defaultEffort = json.optionalString("default_effort")
        contexts = json.objects("contexts").map(ModelContext.init(json:))
        provider = json.optionalString("provider")
    }

    /// One the server doesn't list, of which only what runs it says anything.
    init(unlisted id: String, name: String, agent: Agent, account: String, effort: String?) {
        self.id = id
        self.name = name
        shortName = name
        self.agent = agent
        self.account = account
        efforts = effort.map { [$0] } ?? []
        defaultEffort = effort
        contexts = []
        provider = nil
    }

    /// The name with its provider's, for a list of models without a section for each. Antigravity
    /// runs Claude's models too.
    var nameWithProvider: String {
        let provider = provider ?? (agent == .antigravity ? agent.name : nil)
        return provider.map { "\(name) · \($0)" } ?? name
    }

    /// Whether `id` names it, under its own id or one of its context windows'.
    func named(_ id: String?) -> Bool {
        self.id == id || contexts.contains { $0.model == id }
    }

    /// The context window `id` asks for, or the one it runs with by default.
    func context(_ id: String?) -> ModelContext? {
        contexts.first { $0.model == id } ?? contexts.first(where: \.isDefault)
    }

    /// What a writer can run it at: its efforts but ultracode, which plans with agents.
    var writerEfforts: [String] {
        efforts.filter { $0 != "ultracode" }
    }

    /// What the effort menu offers: the efforts, with the agent's own default as "" ahead of them
    /// only when the server couldn't say which one that is.
    var effortChoices: [String] {
        guard !efforts.isEmpty, defaultEffort == nil else { return efforts }
        return [""] + efforts
    }

    func runs(under account: AgentAccount) -> Bool {
        agent == account.agent && (self.account.isEmpty || self.account == account.id)
    }
}

/// A context window a model runs with, and the model id that asks for it.
struct ModelContext: Equatable, Identifiable {
    /// "200k", "1M".
    let label: String
    let model: String
    let isDefault: Bool

    var id: String { model }

    init(json: JSON) {
        label = json.string("label")
        model = json.string("model")
        isDefault = json.bool("default")
    }
}

/// One of an agent's accounts on a server: the folder its CLI keeps the sign-in in.
struct AgentAccount: Equatable, Identifiable {
    struct Variable: Equatable {
        var name: String
        /// Empty for a sensitive one: its value stays on the server, which keeps it when it is
        /// saved without one.
        var value: String
        var sensitive: Bool
    }

    var id: String
    var agent: Agent
    var name: String
    /// `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. Empty for the default account, which uses the agent's
    /// usual folder.
    var folder: String
    /// A Codex account that keeps only its sign-in in `folder` and shares the rest, its sessions
    /// too, with the default account.
    var sharesSessions: Bool
    var variables: [Variable]
    /// Who is signed in, as the agent's CLI last said.
    let email: String?
    let plan: String?
    /// Its sign-in stopped working.
    let signInAgain: Bool
    /// The server's account for its account's gateway, which serves its turns from the gateway's
    /// accounts. It can't be changed, removed or signed in.
    let gateway: Bool
    /// The one of the gateway's accounts its threads are pinned to, which only agents pick.
    let pin: String?

    init(json: JSON) {
        id = json.string("id")
        agent = Agent(rawValue: json.string("agent")) ?? .claude
        name = json.string("name")
        folder = json.string("folder")
        sharesSessions = json.bool("shares_sessions")
        variables = json.objects("variables").map {
            Variable(name: $0.string("name"), value: $0.string("value"), sensitive: $0.bool("sensitive"))
        }
        email = json.optionalString("email")
        plan = json.optionalString("plan")
        signInAgain = json.bool("sign_in_again")
        gateway = json.bool("gateway")
        pin = json.optionalString("pin")
    }

    /// A new account of `agent`, until the server keeps it.
    init(agent: Agent) {
        id = ""
        self.agent = agent
        name = ""
        folder = ""
        sharesSessions = false
        variables = []
        email = nil
        plan = nil
        signInAgain = false
        gateway = false
        pin = nil
    }

    var json: JSON {
        [
            "id": id, "agent": agent.rawValue, "name": name, "folder": folder, "shares_sessions": sharesSessions,
            "variables": variables.map { ["name": $0.name, "value": $0.value, "sensitive": $0.sensitive] },
        ]
    }

    /// The variable the account's folder is given to its agent as.
    var folderVariable: String {
        switch agent {
        case .claude: "CLAUDE_CONFIG_DIR"
        case .codex: "CODEX_HOME"
        case .antigravity: "GEMINI_HOME"
        case .opencode: "XDG_DATA_HOME"
        }
    }

    var usualFolder: String { agent == .opencode ? "~/.local/share" : "~/.\(folderName)" }

    /// What the agent's folders are called, as `~/.gemini` is Antigravity's.
    private var folderName: String { agent == .antigravity ? "gemini" : agent.rawValue }

    /// The folder the name suggests, as `~/.claude-personal`, with a number when another account
    /// keeps that one.
    func suggestedFolder(besides accounts: [AgentAccount]) -> String {
        guard !name.trimmingCharacters(in: .whitespaces).isEmpty else { return "" }
        let words = name.lowercased().split { !($0.isASCII && ($0.isLetter || $0.isNumber)) }
        let base = "~/.\(folderName)-\(words.isEmpty ? "account" : words.joined(separator: "-"))"
        let taken = Set(accounts.map(\.folder))
        return (1...).lazy.map { $0 == 1 ? base : "\(base)-\($0)" }.first { !taken.contains($0) } ?? base
    }

    /// What signs the account in, run on its server.
    var signInCommand: String {
        let variable = folder.isEmpty ? "" : "\(folderVariable)=\(folder) "
        return switch agent {
        case .claude: variable + "claude auth login"
        case .codex: variable + "codex login"
        case .antigravity: "agy acp --login" + (folder.isEmpty ? "" : " --gemini-dir \(folder)")
        case .opencode: variable + "opencode auth login"
        }
    }
}

/// What a server keeps of the account's other servers' threads, as the core says it.
/// The settings every server of the account has on, those linked later too.
struct AllServers: Equatable {
    /// Some server can keep them; servers too old to don't.
    var available = false
    var continueAfterLimits = false
    var continueAfterRestarts = false
    var pickAccountForNewThreads = false
    var switchAccountsAtLimits = false
    var computerUse = false
    var answerDialogs = false
    var autoApprove = false
    var autoUpdate = false

    init() {}

    init(json: JSON) {
        available = json.bool("available")
        continueAfterLimits = json.bool("continue_after_limits")
        continueAfterRestarts = json.bool("continue_after_restarts")
        pickAccountForNewThreads = json.bool("pick_account_for_new_threads")
        switchAccountsAtLimits = json.bool("switch_accounts_at_limits")
        computerUse = json.bool("computer_use")
        answerDialogs = json.bool("answer_dialogs")
        autoApprove = json.bool("auto_approve")
        autoUpdate = json.bool("auto_update")
    }
}

/// Whether the server's agents can see and use the apps on its screen, and how that stands.
struct ComputerUseStatus: Equatable {
    let enabled: Bool
    /// What it needs before the agents can use it.
    let problem: String?
    /// The button that opens the page the problem names, on the server.
    let opens: OpenSettings?

    init(json: JSON) {
        enabled = json.bool("enabled")
        problem = json.optionalString("problem")
        opens = json.object("opens").map(OpenSettings.init(json:))
    }
}

/// A button that has a Mac server open a page of System Settings, for whoever is at it.
struct OpenSettings: Equatable {
    let pane: String
    let label: String

    init(json: JSON) {
        pane = json.string("pane")
        label = json.string("label")
    }
}

/// What a Mac server says while its program lacks Full Disk Access.
struct FullDiskAccessNotice: Equatable {
    let message: String
    let opens: OpenSettings

    init?(json: JSON) {
        guard let opens = json.object("opens") else { return nil }
        message = json.string("message")
        self.opens = OpenSettings(json: opens)
    }
}

/// What the Screen tab shows in place of the picture: what the server's screen still needs.
struct ScreenSetup: Equatable {
    let message: String
    /// What to run on the server, to copy.
    let command: String?
    /// The button that turns computer use on shows.
    let turnsOn: Bool
    /// Its screen is on its way.
    let starting: Bool
    /// The button that opens the page the message names, on the server.
    let opens: OpenSettings?

    init(json: JSON) {
        message = json.string("message")
        command = json.optionalString("command")
        turnsOn = json.bool("turns_on")
        starting = json.bool("starting")
        opens = json.object("opens").map(OpenSettings.init(json:))
    }
}

/// Whether a server can show its screen, and what keeps it from it.
enum ScreenAvailability: Equatable {
    /// `lockScreen` when a Mac's lock screen can be shown and unlocked too.
    case ready(lockScreen: Bool)
    /// The macOS permissions its program still needs, which its `ScreenSetup` names.
    case needsPermissions
    case unavailable(String)

    init(json: JSON) {
        let state = json.object("state") ?? [:]
        switch state.string("state") {
        case "ready":
            self = .ready(lockScreen: state.bool("lock_screen"))
        case "needs_permissions":
            self = .needsPermissions
        case "unavailable":
            self = .unavailable(state.string("message"))
        default:
            self = .unavailable("Update Motile to see this server's screen.")
        }
    }
}

struct ServerSync: Equatable {
    enum State: String {
        case synced, copying, waiting, failed, off
    }

    let state: State
    /// "Synced", "Syncing · 48%", "Couldn't sync from vibe".
    let text: String
    /// Why the last round couldn't copy to it.
    let error: String?
    /// When a round last left its copies whole.
    let syncedAt: Double?

    init(json: JSON) {
        state = State(rawValue: json.string("state")) ?? .off
        text = json.string("text")
        error = json.optionalString("error")
        syncedAt = (json["synced_at"] as? NSNumber)?.doubleValue
    }
}

/// The servers a server's threads and bots work on, it first then those it links to, and those
/// that link to it.
struct ServerAccess: Equatable {
    struct Linked: Equatable, Identifiable {
        let id: String
        let name: String
        let icon: ServerIcon
    }

    let controls: [Linked]
    /// "Controls".
    let controlsTitle: String
    /// "studio, lab, workshop".
    let controlsText: String
    let controlledBy: [Linked]
    /// "Controlled By".
    let controlledByTitle: String
    /// "laptop, office", or empty when none does.
    let controlledByText: String

    init(json: JSON) {
        let linked = { (key: String) in
            json.objects(key).map {
                Linked(id: $0.string("id"), name: $0.string("name"), icon: ServerIcon(name: $0.string("icon")))
            }
        }
        controls = linked("controls")
        controlsTitle = json.string("controls_title")
        controlsText = json.string("controls_text")
        controlledBy = linked("controlled_by")
        controlledByTitle = json.string("controlled_by_title")
        controlledByText = json.string("controlled_by_text")
    }
}

struct Server: Equatable, Identifiable {
    /// A removed server's bot that a connected server can take over.
    struct CopiedBot: Equatable, Identifiable {
        let id: String
        let name: String
        let shape: BotShape
        let color: BotColor

        init(json: JSON) {
            id = json.string("id")
            name = json.string("name")
            let face = json.object("face") ?? [:]
            shape = BotShape(rawValue: face.string("shape")) ?? .circle
            color = BotColor(rawValue: face.string("color")) ?? .blue
        }
    }

    /// What a server's machine has, a fact each.
    struct Machine: Equatable {
        /// "macOS 27.2".
        let os: String
        let mark: ServerStats.Row.Mark?
        /// "12 cores".
        let cores: String
        /// "16 GB".
        let memory: String

        init(json: JSON) {
            os = json.string("os")
            mark = json.optionalString("mark").flatMap(ServerStats.Row.Mark.init(rawValue:))
            cores = json.string("cores")
            memory = json.string("memory")
        }
    }

    enum State: String {
        case connecting, connected, disconnected, refused
        /// It is sometimes off and can't be reached now, which is nothing to warn about.
        case off
        /// It runs a newer Motile than this client can read: the client has to be updated.
        case clientOutdated = "client_outdated"
        /// It runs an older Motile than this client can read: it has to be updated.
        case serverOutdated = "server_outdated"
    }

    let id: String
    let name: String
    /// The name cut short, for the places a long name crowds.
    let shortName: String
    let platform: String
    /// The server was removed from the account. Its threads are the copies the account's other
    /// servers keep, to read and to go on with on another server.
    let removed: Bool
    /// It is being deleted completely.
    let deleting: Bool
    /// It is off some of the time, as a machine that sleeps.
    let sometimesOff: Bool
    /// The icon it is shown with: the one chosen for it, else `detectedIcon`.
    let icon: ServerIcon
    /// The icon its machine says it is.
    let detectedIcon: ServerIcon
    /// What its machine has, once it has said.
    let machine: Machine?
    /// The version the other servers keep an update to for it, until it is back.
    let queuedUpdate: String?
    let state: State
    let error: String?
    /// "relay" or "direct".
    var path: String?
    let home: String
    /// Where new projects and clones go. Older servers don't say, and put them in `~/projects`.
    let projectsFolder: String?
    /// The version of the server's program.
    let version: String
    let protocolVersion: Int
    let models: [ModelInfo]
    /// What its writers run: titles, commit messages and pull requests, and dictations' cleanup.
    let textWriter: WriterPick
    let dictationWriter: WriterPick
    let askWriter: WriterPick
    /// It takes an effort for its writers and a writer for dictations.
    let picksWriters: Bool
    /// What the server does with pull requests by itself.
    let doneOnMerge: Bool
    let cleanMergedWorktrees: WorktreeCleanup
    let pullDefaultBranch: Bool
    /// What the server goes on with by itself: threads whose usage limit reset, and threads whose
    /// agents worked when it restarted.
    let continueAfterLimits: Bool
    /// It installs each new release by itself; nil for a server too old to.
    let autoUpdate: Bool?
    /// Its agents answer the system's dialogs themselves; nil for a server too old to.
    let answerDialogs: Bool?
    /// It allows what agents with full access still ask for; nil for a server too old to.
    let autoApprove: Bool?
    let continueAfterRestarts: Bool
    /// Which account of its agent its threads take by themselves: a new thread the one with the
    /// most room, and a thread whose account reached its usage limit too.
    let picksAccountForNewThreads: Bool
    let switchesAccountsAtLimits: Bool
    /// How the writer there is told to name branches, and what that is until it is changed.
    let branchInstructions: String
    let defaultBranchInstructions: String
    /// It ends the names of the branches it makes with random characters; nil from a server too old to.
    let randomBranchSuffix: Bool?
    /// The agents installed on the server, with their versions.
    let agents: [Agent: String]
    /// Every agent the server knows, installed or not, with its newest release and its update.
    let agentReleases: [AgentRelease]
    /// The agents' accounts, the default ones first.
    let agentAccounts: [AgentAccount]
    /// The shorter names of its models, and those of the models its threads and bots run that it
    /// doesn't list, by model id.
    let shortModelNames: [String: String]
    /// The account a new thread is better off starting on, by account id and model id.
    let roomierAccounts: [String: [String: String]]
    /// What each agent account has used of its limits, by account id.
    let accountLimits: [String: [LimitsReport.Window]]
    /// The limit resets of each account that holds some, by account id.
    let accountResets: [String: LimitResets]
    /// The name of the gateway's account whose limits a Gateway account's are, by account id.
    let nextAccounts: [String: String]
    /// Its agents' accounts' ids, the one a new thread would start on first.
    let accountsByRoom: [String]
    /// Whether the server has ever told us about itself.
    let known: Bool
    /// The update the server is putting in place, as it last said.
    let update: ServerUpdate?
    /// How its copies of the account's other servers' threads stand.
    let sync: ServerSync?
    /// Nil for a server that can't give its agents its screen.
    let computerUse: ComputerUseStatus?
    /// Nil for a server that can't show its screen.
    let screen: ScreenAvailability?
    /// What its Screen tab shows in place of the picture: what its screen still needs.
    let screenSetup: ScreenSetup?
    /// Nil unless it is a Mac whose program lacks Full Disk Access.
    let fullDiskAccess: FullDiskAccessNotice?
    /// It keeps terminals for its threads.
    let terminals: Bool
    /// Since when the client has lost its connection to it, in seconds since 1970.
    let offlineSince: Double?
    /// The servers it controls, itself first, and those that control it.
    let access: ServerAccess
    /// A removed server's bots that a connected server can take over, and those servers' ids.
    let copiedBots: [CopiedBot]
    let botTakers: [String]

    init(json: JSON) {
        id = json.string("id")
        name = json.string("name")
        shortName = json.string("short_name")
        platform = json.string("platform")
        removed = json.bool("removed")
        deleting = json.bool("deleting")
        sometimesOff = json.bool("sometimes_off")
        icon = ServerIcon(name: json.string("icon"))
        detectedIcon = ServerIcon(name: json.string("detected_icon"))
        machine = json.object("machine").map(Machine.init(json:))
        queuedUpdate = json.optionalString("queued_update")
        state = State(rawValue: json.string("state")) ?? .connecting
        error = json.optionalString("error")
        path = json.optionalString("path")
        roomierAccounts = json["roomier_accounts"] as? [String: [String: String]] ?? [:]
        accountLimits = (json["account_limits"] as? [String: [JSON]] ?? [:]).mapValues { $0.map(LimitsReport.Window.init(json:)) }
        nextAccounts = json["next_accounts"] as? [String: String] ?? [:]
        accountResets = (json["account_resets"] as? [String: JSON] ?? [:]).mapValues(LimitResets.init(json:))
        accountsByRoom = json.strings("accounts_by_room")
        sync = json.object("sync").map(ServerSync.init(json:))
        computerUse = json.object("computer_use").map(ComputerUseStatus.init(json:))
        screenSetup = json.object("screen_setup").map(ScreenSetup.init(json:))
        fullDiskAccess = json.object("full_disk_access").flatMap(FullDiskAccessNotice.init(json:))
        offlineSince = json.optionalDouble("offline_since")
        access = ServerAccess(json: json.object("access") ?? [:])
        copiedBots = json.objects("copied_bots").map(CopiedBot.init(json:))
        botTakers = json.strings("bot_takers")
        let info = json.object("info")
        known = info != nil
        home = info?.string("home") ?? ""
        projectsFolder = info?.optionalString("projects_folder")
        let version = info?.string("version") ?? ""
        self.version = version
        update = info?.object("update").map { ServerUpdate(json: $0, from: version) }
        screen = info?.object("screen").map(ScreenAvailability.init(json:))
        terminals = info?.bool("terminals") ?? false
        protocolVersion = (info?["protocol"] as? NSNumber)?.intValue ?? 0
        shortModelNames = json["short_model_names"] as? [String: String] ?? [:]
        models = (info?.objects("models") ?? []).map { ModelInfo(json: $0, shortNames: json.object("short_model_names")) }
        let writers = info?.object("writers")
        picksWriters = writers != nil
        textWriter = writers?.object("text").map(WriterPick.init(json:)) ?? WriterPick(model: info?.optionalString("text_model"), effort: nil)
        dictationWriter = writers?.object("dictation").map(WriterPick.init(json:)) ?? WriterPick(model: nil, effort: nil)
        askWriter = writers?.object("ask").map(WriterPick.init(json:)) ?? WriterPick(model: nil, effort: nil)
        let settings = info?.object("pull_request_settings")
        doneOnMerge = settings?.bool("done_on_merge") ?? false
        cleanMergedWorktrees = WorktreeCleanup(rawValue: settings?.string("clean_merged_worktrees") ?? "") ?? .off
        pullDefaultBranch = settings?.bool("pull_default_branch") ?? false
        let continues = info?.object("continue_settings")
        continueAfterLimits = continues?.bool("after_limits") ?? false
        autoUpdate = info?["auto_update"] as? Bool
        answerDialogs = info?["answer_dialogs"] as? Bool
        autoApprove = info?["auto_approve"] as? Bool
        continueAfterRestarts = continues?.bool("after_restarts") ?? false
        let switching = info?.object("account_switching")
        picksAccountForNewThreads = switching?.bool("new_threads") ?? false
        switchesAccountsAtLimits = switching?.bool("at_limits") ?? false
        let naming = info?.object("branch_instructions")
        branchInstructions = naming?.string("text") ?? ""
        defaultBranchInstructions = naming?.string("default") ?? ""
        randomBranchSuffix = naming?["random_suffix"] as? Bool
        agentReleases = (info?.objects("agents") ?? []).compactMap(AgentRelease.init(json:))
        agents = Dictionary(uniqueKeysWithValues: agentReleases.compactMap { release in release.version.map { (release.agent, $0) } })
        let accounts = (info?.objects("agent_accounts") ?? []).map(AgentAccount.init(json:))
        // A server from before accounts runs only Claude Code and Codex.
        agentAccounts = accounts.isEmpty ? [Agent.claude, .codex].map(Server.defaultAccount(of:)) : accounts
    }

    /// The account a server from before accounts has for each agent.
    private static func defaultAccount(of agent: Agent) -> AgentAccount {
        var account = AgentAccount(agent: agent)
        account.id = agent.rawValue
        account.name = "Default"
        return account
    }

    /// The installed agents a newer release is out for, which the server can update.
    var agentsBehind: [AgentRelease] {
        agentReleases.filter { $0.behind && $0.updateCommand != nil }
    }

    /// Whether threads there can move between accounts and agents.
    var switchesAccounts: Bool { protocolVersion >= 19 }

    /// Whether it picks the account for new threads and switches accounts at usage limits itself.
    var keepsAccountSwitching: Bool { protocolVersion >= 61 }

    /// Whether it signs its agents' accounts in for the client.
    var signsInAccounts: Bool { protocolVersion >= 31 }

    /// Whether it signs the agent's accounts in for the client, which it learned one agent at a time.
    func signsIn(_ agent: Agent) -> Bool {
        switch agent {
        case .claude: signsInAccounts
        case .codex: protocolVersion >= 42
        case .antigravity: protocolVersion >= 52
        case .opencode: protocolVersion >= 65
        }
    }

    /// Whether the server keeps where the user moves its threads in the sidebar.
    var movesThreads: Bool { protocolVersion >= 21 }

    /// Whether it answers what is asked in the command panel.
    var answersPanel: Bool { protocolVersion >= 70 }

    /// Whether its threads can have side chats.
    var sideChats: Bool { protocolVersion >= 44 }
    /// It forks threads and merges the forks back.
    var forks: Bool { protocolVersion >= 68 }

    /// Whether its threads can be snoozed.
    var snoozes: Bool { protocolVersion >= 38 }

    /// Whether the server asks its agents for their models when asked to.
    var refreshesModels: Bool { protocolVersion >= 23 }

    /// Whether its branches are named the server's own way: by its instructions, with the random suffix.
    var namesBranchesByDefault: Bool { branchInstructions == defaultBranchInstructions && randomBranchSuffix != false }

    /// Whether the server can keep its projects' folders pulled on their default branch.
    var pullsDefaultBranch: Bool { protocolVersion >= 25 }

    /// What the server can do with a worktree once its pull request merges.
    var worktreeCleanups: [WorktreeCleanup] { protocolVersion >= 47 ? WorktreeCleanup.allCases : [.off, .delete] }

    /// The path with its home folder as `~`.
    func shown(_ path: String) -> String {
        ThreadFolderLabel.shortened(path, home: home)
    }

    /// Where new projects and clones go, as the user reads it.
    var projectsFolderShown: String {
        projectsFolder.map(shown) ?? "~/projects"
    }

    /// The agent's accounts a person picks from: all but those pinned to one of the gateway's
    /// accounts, which only agents pick.
    func accounts(of agent: Agent) -> [AgentAccount] {
        agentAccounts.filter { $0.agent == agent && $0.pin == nil }
    }

    /// The models its writer runs, each once however many accounts run it, for picking one by its id.
    var writerModels: [ModelInfo] {
        var seen = Set<String>()
        return models.filter { seen.insert($0.id).inserted }
    }

    /// The account with that id, or the agent's default one.
    func account(_ id: String?, of agent: Agent) -> AgentAccount? {
        agentAccounts.first { $0.agent == agent && $0.id == id } ?? accounts(of: agent).first
    }

    /// An agent's first account is its default.
    func isDefault(_ account: AgentAccount) -> Bool {
        accounts(of: account.agent).first?.id == account.id
    }

    /// The model with that id as the account lists it, or else the first one offered: of the
    /// account's agent, as another agent can have a model of the same id.
    static func model(_ id: String?, account: String?, among models: [ModelInfo]) -> ModelInfo? {
        let agent = models.first { $0.account == account }?.agent
        let offered = models.filter { agent == nil || $0.agent == agent }
        let named = offered.filter { $0.named(id) }
        let listedByAccount = { (model: ModelInfo) in model.account.isEmpty || model.account == account }
        return named.first(where: listedByAccount) ?? named.first ?? offered.first(where: listedByAccount) ?? offered.first
    }

    /// The model a thread or a bot runs, as its account lists it, or by its own name when the server
    /// doesn't list it. Nil while the server lists none of its agent's.
    func running(_ id: String?, account: String, of agent: Agent, effort: String?) -> ModelInfo? {
        guard let offer = Server.model(id, account: account, among: models.filter { $0.agent == agent }) else { return nil }
        guard !offer.named(id) else { return offer }
        let effort = effort.flatMap { $0.isEmpty ? nil : $0 }
        return ModelInfo(unlisted: id ?? "", name: name(ofModel: id, agent: agent), agent: agent, account: account, effort: effort)
    }

    /// The name of a model the server may not list, or its agent's without one.
    func name(ofModel id: String?, agent: Agent) -> String {
        id.map { shortModelNames[$0] ?? $0 } ?? agent.name
    }

    /// The model and account a draft keeps when it moves here from `other`: the model it shows
    /// there, when this server runs it too, on the same account if this server has it, or else on
    /// `remembered`, the one last chosen here.
    func keeps(model id: String?, account: String?, from other: Server, remembered: String?) -> (model: String, account: String)? {
        guard let shown = Server.model(id, account: account, among: other.models) else { return nil }
        let modelID = id.flatMap { shown.named($0) ? $0 : nil } ?? shown.id
        let shownAccount = other.account(account, of: shown.agent)
        let same = accounts(of: shown.agent).first { $0.id == shownAccount?.id }
        guard let kept = same ?? self.account(remembered, of: shown.agent),
              models.contains(where: { $0.named(modelID) && $0.runs(under: kept) }) else { return nil }
        return (modelID, kept.id)
    }

    /// The account and model a new thread starts on, when another account of its agent runs the
    /// model and has used clearly less of its limits.
    func roomier(than accountID: String?, model id: String?) -> (account: String, model: String)? {
        guard let model = Server.model(id, account: accountID, among: models), let account = account(accountID, of: model.agent),
              let roomier = roomierAccounts[account.id]?[model.id] else { return nil }
        return (roomier, model.id)
    }

    /// The model's name, with the account's when its agent has more than one. The Gateway account,
    /// whose threads the gateway places, has no name of its own to show: the gateway's symbol says it.
    func label(of model: ModelInfo, account id: String?) -> String {
        guard accounts(of: model.agent).count > 1, let account = account(id, of: model.agent) else { return model.shortName }
        guard !account.gateway || account.pin != nil else { return model.shortName }
        return "\(model.shortName) · \(account.name)"
    }

    /// Whether the account runs through the gateway, which the gateway's symbol after its name says.
    func runsThroughGateway(_ id: String?, of agent: Agent) -> Bool {
        account(id, of: agent)?.gateway ?? false
    }

    /// Whether the account is pinned to one of the gateway's, which a pin after the gateway's symbol says.
    func runsPinned(_ id: String?, of agent: Agent) -> Bool {
        account(id, of: agent).map { $0.gateway && $0.pin != nil } ?? false
    }
}

/// A branch of a project's repository.
struct Branch: Equatable, Identifiable {
    let name: String
    let current: Bool
    /// The one the remote starts new work from.
    let isDefault: Bool
    /// Only on the remote so far.
    let remote: Bool

    var id: String { name }

    init(json: JSON) {
        name = json.string("name")
        current = json.bool("current")
        isDefault = json.bool("default")
        remote = json.bool("remote")
    }
}

struct GitStatus: Equatable {
    /// `nil` when no branch is checked out.
    let branch: String?
    /// The checked-out branch is the one the remote starts new work from.
    let isDefault: Bool
    /// The branch new work starts from. `nil` from a server that doesn't say yet.
    let defaultBranch: String?
    /// The checked-out branch has a commit a worktree can start from.
    let hasCommit: Bool
    let remote: Bool
    let added: Int
    let removed: Int
    let pullRequest: PullRequest?

    init(json: JSON) {
        branch = json.optionalString("branch")
        isDefault = json.bool("default")
        defaultBranch = json.optionalString("default_branch")
        hasCommit = !json.bool("no_commit")
        remote = json.bool("remote")
        added = json.int("added")
        removed = json.int("removed")
        pullRequest = json.object("pull_request").map { PullRequest(json: $0) }
    }
}

struct PullRequest: Equatable {
    enum State {
        case open
        case draft
        case merged
        /// Closed without being merged.
        case closed

        var symbol: Symbol {
            switch self {
            case .open: .gitPullRequest
            case .draft: .gitPullRequestDraft
            case .merged: .gitMerge
            case .closed: .gitPullRequestClosed
            }
        }
    }

    let number: Int
    let title: String
    let url: String
    let state: State

    init(json: JSON) {
        number = json.int("number")
        title = json.string("title")
        url = json.string("url")
        if json.bool("merged") {
            state = .merged
        } else if json.bool("closed") {
            state = .closed
        } else {
            state = json.bool("draft") ? .draft : .open
        }
    }
}

/// The git button of a project, as the core worked it out: what it does when clicked, the menu
/// behind it and what is said under the menu.
struct GitControl: Equatable {
    let quick: GitQuick
    let menu: [GitMenuItem]
    let warning: String?

    init(json: JSON) {
        quick = GitQuick(json: json.object("quick") ?? [:])
        menu = json.objects("menu").map { GitMenuItem(json: $0) }
        warning = json.optionalString("warning")
    }
}

/// The symbol of a git action, as the server spells it: "commit_push".
enum GitSymbol {
    static func symbol(for action: String?) -> Symbol {
        switch action {
        case "pull": .cloudDownload
        case "push", "commit_push", "commit_push_pr": .cloudUpload
        case "create_pr": .gitPullRequestCreate
        default: .gitCommitHorizontal
        }
    }
}

/// What the button does: an action, or opening the pull request at `url`. With neither it is
/// off, and `hint` says why.
struct GitQuick: Equatable {
    let label: String
    /// Said before the label: "Merged".
    let state: String?
    let action: String?
    let url: String?
    let hint: String?
    let confirm: GitConfirm?
    /// The pull request the button opens, for its symbol and its title.
    let pullRequest: PullRequest?

    init(json: JSON) {
        label = json.string("label")
        state = json.optionalString("state")
        action = json.optionalString("action")
        url = json.optionalString("url")
        hint = json.optionalString("hint")
        confirm = json.object("confirm").map { GitConfirm(json: $0) }
        pullRequest = json.object("pull_request").map { PullRequest(json: $0) }
    }

    var title: String {
        guard let state else { return label }
        return "\(state) \(label)"
    }
}

struct GitMenuItem: Equatable, Identifiable {
    let label: String
    let action: String
    /// Why it can't run now.
    let reason: String?
    let confirm: GitConfirm?

    var id: String { action }

    init(json: JSON) {
        label = json.string("label")
        action = json.string("action")
        reason = json.optionalString("reason")
        confirm = json.object("confirm").map { GitConfirm(json: $0) }
    }
}

/// Asked before an action that pushes from the default branch.
struct GitConfirm: Equatable {
    let title: String
    let description: String
    let proceed: String
    let branchOff: String

    init(json: JSON) {
        title = json.string("title")
        description = json.string("description")
        proceed = json.string("proceed")
        branchOff = json.string("branch_off")
    }
}

enum GitStage: String {
    case message
    case commit
    case push
    case pullRequestText = "pull_request_text"
    case pullRequest = "pull_request"
    case pull
    case merge
    case autoMerge = "auto_merge"
    case updateBranch = "update_branch"
    case close
    case reopen
    case revert
    /// A stage of a newer server.
    case unknown

    var label: String {
        switch self {
        case .message: "Writing Commit"
        case .commit: "Committing"
        case .push: "Pushing"
        case .pullRequestText: "Writing PR"
        case .pullRequest: "Creating PR"
        case .pull: "Pulling"
        case .merge: "Merging PR"
        case .autoMerge: "Setting Auto-Merge"
        case .updateBranch: "Updating Branch"
        case .close: "Closing PR"
        case .reopen: "Reopening PR"
        case .revert: "Reverting PR"
        case .unknown: "Working"
        }
    }
}

/// What a git action or a project add did, or why it couldn't, or why a server can't be reached,
/// shown at the top of the thread until it is dismissed. A git toast belongs to its checkout, a
/// server's to that server's threads; a project's shows anywhere.
struct Toast: Equatable {
    var checkoutID: String?
    let title: String
    var description: String?
    var failed = false
    /// Still under way, like a clone.
    var pending = false
    /// The pull request to open.
    var url: String?
    /// The action that follows, like a push after a commit.
    var next: String?
    /// The project to open a thread in.
    var projectID: String?
    /// The thread that started, to open.
    var threadID: String?
    /// The server that can't be reached.
    var serverID: String?
    /// The alert whose thread it opens.
    var alert: AlertToast?
    /// The clone to try again into a folder that is free.
    var cloneAs: CloneRetry?

    var nextLabel: String? {
        switch next {
        case "push": "Push"
        case "create_pr": "Create PR"
        default: nil
        }
    }
}

/// What a shortcut did that nothing else on screen shows, said for a moment under the toast.
enum Notice: Equatable {
    case theme(Appearance)
    case copied(String)
}

/// A repository to clone again, into a folder of another name.
struct CloneRetry: Equatable {
    let repo: String
    let serverID: String
    let folder: String
}

/// The folder a new project or a clone would have, which is taken: by a project when
/// `projectID` says which, else by a folder. `freeName` is the first name beside it that isn't.
struct ProjectTaken: Equatable {
    let serverID: String
    let path: String
    let projectID: String?
    let freeName: String

    init(serverID: String, json: JSON) {
        self.serverID = serverID
        path = json.string("path")
        projectID = json.optionalString("project_id")
        freeName = json.string("free_name")
    }

    var name: String {
        CoreBridge.pathName(path)
    }
}

/// The thread an alert's toast is about, and where it is.
struct AlertToast: Equatable {
    let kind: AlertKind
    let serverID: String
    let threadID: String
    let project: String
    let serverName: String
}

/// An action that waits for the user to say where it should happen.
/// A program's `run` that waits for the user to allow the command.
struct ProgramConfirm: Identifiable {
    let threadID: String
    let rowID: String
    let callID: UInt64
    let command: String

    var id: String { "\(rowID)/\(callID)" }

    /// What the user is asked, with the command as it will run.
    func confirmation(_ store: AppStore) -> Confirmation {
        Confirmation(
            title: "Run This Command?", message: command,
            answers: [Answer(title: "Run", variant: .primary) { store.answer(self, allow: true) }],
            dismissal: "Don’t Run")
    }
}

struct PendingGit: Equatable, Identifiable {
    let project: Project
    let action: String
    let confirm: GitConfirm
    var message: String?
    var paths: [String] = []

    var id: String { "\(project.id):\(action)" }
}

/// A file with changes that aren't committed.
struct ChangedFile: Equatable, Identifiable {
    let path: String
    let change: String
    let added: Int
    let removed: Int

    var id: String { path }

    init(json: JSON) {
        path = json.string("path")
        change = json.string("change")
        added = json.int("added")
        removed = json.int("removed")
    }
}

/// A git worktree of a project, made for the thread whose `cwd` it is.
struct Worktree: Equatable {
    let path: String
    let branch: String?
    let git: GitStatus?
    let gitControl: GitControl?
}

struct Project: Equatable, Identifiable {
    let id: String
    let serverID: String
    let path: String
    let name: String
    private(set) var branch: String?
    /// What its server last read from git there.
    private(set) var git: GitStatus?
    /// The git button for its repository.
    private(set) var gitControl: GitControl?
    /// The worktree of the thread the project is seen from, when it works in one.
    private(set) var worktree: Worktree?
    let worktrees: [Worktree]
    /// The shell script that runs in every new worktree.
    let setup: String?
    /// The icon as a file on this Mac, once the core has fetched it.
    let iconPath: String?
    /// Its server's "No project": each of its threads works in a folder of its own.
    let noProject: Bool
    /// The same on every server that has the project, which a picker lists once.
    let key: String
    let createdAt: Double

    static let noProjectKey = "no-project"

    init(json: JSON, serverID: String) {
        id = json.string("id")
        key = json.string("key")
        self.serverID = serverID
        path = json.string("path")
        name = json.string("name")
        branch = json.optionalString("branch")
        git = json.object("git").map { GitStatus(json: $0) }
        gitControl = json.object("git_control").map { GitControl(json: $0) }
        let controls = json.object("worktree_controls")
        worktrees = json.objects("worktrees").map { worktree in
            let path = worktree.string("path")
            return Worktree(
                path: path, branch: worktree.optionalString("branch"), git: worktree.object("git").map { GitStatus(json: $0) },
                gitControl: controls?.object(path).map { GitControl(json: $0) })
        }
        setup = json.optionalString("setup")
        iconPath = json.optionalString("icon_path")
        noProject = json.bool("no_project")
        createdAt = json.double("created_at")
    }

    /// How a new thread's headline reads with the project picked: "Let’s build in motile", or
    /// "Let’s build without a project".
    static func headline(_ project: Project?) -> (lead: String, name: String) {
        guard let project else { return ("Let’s build in", "a project") }
        return project.noProject ? ("Let’s build", "without a project") : ("Let’s build in", project.name)
    }

    /// Names the folder git works in for it: its worktree, or the project's folder.
    var checkoutID: String { "\(id):\(worktree?.path ?? path)" }

    /// The pull request that was opened for the thread, or the one of its worktree's branch.
    /// The project's own folder is shared by its threads, so its branch says nothing of one.
    func pullRequest(of thread: ThreadInfo) -> PullRequest? {
        thread.pullRequest ?? worktrees.first { $0.path == thread.cwd }?.git?.pullRequest
    }

    /// The project as the thread works in it: with the branch and the git state of its worktree,
    /// when it has one.
    func seen(from thread: ThreadInfo) -> Project {
        guard let worktree = worktrees.first(where: { $0.path == thread.cwd }) else { return self }
        var seen = self
        seen.worktree = worktree
        seen.branch = worktree.branch
        seen.git = worktree.git
        seen.gitControl = worktree.gitControl
        return seen
    }
}

/// The part of the Mac's composer its picker opened from, whose column the arrow keys start in.
enum ComposerPickerPart: Equatable {
    case model, effort, access
}

enum Access: String, CaseIterable, Identifiable, Codable {
    case supervised
    case acceptEdits = "accept_edits"
    case auto
    case full

    var id: String { rawValue }

    var label: String {
        switch self {
        case .supervised: "Supervised"
        case .acceptEdits: "Auto-Accept Edits"
        case .auto: "Auto"
        case .full: "Full Access"
        }
    }

    var detail: String {
        switch self {
        case .supervised: "Ask before commands and file changes."
        case .acceptEdits: "Approve edits, ask before the rest."
        case .auto: "The agent approves routine actions itself."
        case .full: "Run commands and edits without asking."
        }
    }

    var symbol: Symbol {
        switch self {
        case .supervised: .lock
        case .acceptEdits: .pencilLine
        case .auto: .sparkles
        case .full: .shieldOff
        }
    }
}

/// What a turn runs with.
struct RunSettings: Equatable {
    var agent: Agent
    var account: String
    /// nil for the agent's own default.
    var model: String?
    /// nil for the model's default.
    var effort: String?
}

extension RunSettings {
    init(json: JSON) {
        agent = Agent(rawValue: json.string("agent")) ?? .claude
        account = json.optionalString("agent_account").flatMap { $0.isEmpty ? nil : $0 } ?? agent.rawValue
        model = json.optionalString("model")
        effort = json.optionalString("effort")
    }

    var json: JSON {
        var json: JSON = ["agent": agent.rawValue, "agent_account": account]
        json["model"] = model
        json["effort"] = effort
        return json
    }
}

/// What the user picked for a thread's next message, which is what changes the thread.
struct ThreadPick: Equatable {
    var settings: RunSettings
    /// The model the message switches the thread to, unless only the effort or the like differs.
    var switchesTo: HandoffEnd?
}

/// A model with its account, as where a thread switches models names each.
struct HandoffEnd: Equatable {
    let agent: Agent
    let label: String
    let account: String?
    let gateway: Bool
    let pinned: Bool

    init(json: JSON?) {
        agent = Agent(rawValue: json?.string("agent") ?? "") ?? .claude
        label = json?.string("label") ?? ""
        account = json?.optionalString("account")
        gateway = json?.bool("gateway") ?? false
        pinned = json?.bool("pinned") ?? false
    }
}

struct ThreadInfo: Equatable, Identifiable {
    let id: String
    let serverID: String
    var title: String
    let projectID: String
    let cwd: String
    var agent: Agent
    /// The id of the agent's account the thread works with.
    var agentAccount: String
    var model: String?
    var effort: String?
    /// What its next message runs with, when that differs from what it runs with now.
    var pick: ThreadPick?
    var access: Access
    let createdAt: Double
    let updatedAt: Double
    var archivedAt: Double?
    /// It is snoozed until then.
    var snoozedUntil: Double?
    /// It woke from a snooze by itself since the user last looked at it.
    let woke: Bool
    /// The part of the sidebar it is listed in.
    var section: ThreadSection
    /// Where the sidebar lists it among the active threads, the highest first: when it was
    /// created, last finished, or came back from the archive or a snooze, until the user moves it.
    var position: Double
    /// Where the sidebar lists it among the working threads, the highest first: when it was
    /// created, until the user moves it.
    var workingPosition: Double
    let running: Bool
    /// The turn is over, but the agent still watches something it left running.
    let monitoring: Bool
    let needsApproval: Bool
    /// What the tool call that waits for the user asks of them.
    let asking: Ask?
    /// How many agents the thread's agent has started that still work.
    let agents: Int
    let turnEndedAt: Double?
    /// What the turn that runs, or else the last one, ran with.
    let lastRun: RunSettings?
    /// The pull request that was opened for it or linked to it.
    let pullRequest: PullRequest?
    /// Its agent is told what happens on its pull request.
    let watching: Bool
    /// What a commit, a push or the like that was started from it is at.
    let gitStage: GitStage?
    /// Its server was asked to delete it and hasn't yet.
    let deleting: Bool
    /// Why the agent stopped before it finished, until it works again.
    var interruption: Interruption?
    let unread: Bool
    /// The thread whose agent started this one, or whose side chat it is. The sidebar lists only
    /// threads without one.
    let parentID: String?
    /// The user started it beside its parent, to ask about the parent without adding to it.
    let isSideChat: Bool
    /// How the agents its agent started are doing, theirs too.
    let children: ThreadChildren?
    /// The terminals its server keeps for it, in the order they were opened.
    let terminals: [String]
    /// Where it went on on another server, or else came from.
    let moved: MovedThread?
    /// Where it goes, until it is there.
    var moving: MovingThread?
    /// The id of the server group it was started from.
    let serverGroup: String?
    /// It went on on another server and is kept here to read: it has no composer.
    let readOnly: Bool
    /// Its server is out of reach: this is how it was when the client last reached it.
    let outOfReach: Bool
    /// It holds so many of the user's messages that deleting it asks for words to be typed.
    let long: Bool
    /// Its replies can be forked. It can be forked from its last one while its agent rests.
    let forks: Bool
    /// The thread it was forked from, while it has something new to merge back there.
    let mergesInto: String?
    /// The system dialogs open on its server's screen that may hold up its agent's commands.
    var dialogs: [ScreenDialog]
    /// What its agent works towards, or how that ended until the user puts it away.
    var goal: ThreadGoal?

    init(json: JSON) {
        id = json.string("id")
        serverID = json.string("server_id")
        title = json.string("title")
        projectID = json.string("project_id")
        cwd = json.string("cwd")
        agent = Agent(rawValue: json.string("agent")) ?? .claude
        agentAccount = json.optionalString("agent_account").flatMap { $0.isEmpty ? nil : $0 } ?? agent.rawValue
        model = json.optionalString("model")
        effort = json.optionalString("effort")
        pick = json.object("pick").map {
            ThreadPick(settings: RunSettings(json: $0), switchesTo: $0.object("switches_to").map(HandoffEnd.init(json:)))
        }
        access = Access(rawValue: json.string("access")) ?? .full
        createdAt = json.double("created_at")
        updatedAt = json.double("updated_at")
        archivedAt = json.optionalDouble("done_at")
        snoozedUntil = json.optionalDouble("snoozed_until")
        woke = json.bool("woke")
        section = ThreadSection(rawValue: json.string("section")) ?? .active
        // A server from before positions lists its threads by when they were created.
        let position = json.double("position")
        self.position = position > 0 ? position : createdAt
        let workingPosition = json.double("working_position")
        self.workingPosition = workingPosition > 0 ? workingPosition : createdAt
        running = json.bool("running")
        monitoring = json.bool("monitoring")
        needsApproval = json.bool("needs_approval")
        // A server from before `asking` only says that something waits.
        asking = needsApproval ? Ask(rawValue: json.string("asking")) ?? .approval : nil
        agents = json.int("agents")
        turnEndedAt = json.optionalDouble("turn_ended_at")
        lastRun = json.object("last_run").map(RunSettings.init(json:))
        pullRequest = json.object("pull_request").map { PullRequest(json: $0) }
        watching = json.bool("watching")
        gitStage = json.optionalString("git_stage").map { GitStage(rawValue: $0) ?? .unknown }
        deleting = json.bool("deleting")
        interruption = json.object("interruption").flatMap { Interruption(json: $0) }
        unread = json.bool("unread")
        parentID = json.object("parent")?.optionalString("thread_id")
        isSideChat = json.object("parent")?.bool("side") ?? false
        children = json.object("children").map(ThreadChildren.init(json:))
        terminals = json.strings("terminals")
        moved = json.object("moved").map(MovedThread.init(json:))
        moving = json.object("moving_to").map(MovingThread.init(json:))
        serverGroup = json.optionalString("server_group")
        readOnly = json.bool("read_only")
        outOfReach = json.bool("out_of_reach")
        long = json.bool("long")
        forks = json.bool("forks")
        mergesInto = json.optionalString("merges_into")
        dialogs = json.objects("dialogs").map(ScreenDialog.init(json:))
        goal = json.object("goal_shown").flatMap(ThreadGoal.init(json:))
    }

    var isArchived: Bool { archivedAt != nil }
    /// Neither archived nor snoozed.
    var isAwake: Bool { section == .active || section == .working }

    /// The ids of the threads listed after the one with `id`.
    static func following(_ id: String?, in listed: [ThreadInfo]) -> [String] {
        guard let index = listed.firstIndex(where: { $0.id == id }) else { return [] }
        return listed[(index + 1)...].map(\.id)
    }

    var runs: RunSettings { RunSettings(agent: agent, account: agentAccount, model: model, effort: effort) }

    /// What its last turn ran with, or its first will.
    var ran: RunSettings { lastRun ?? runs }

    /// What the user's next message runs with, which its composer shows.
    var next: RunSettings { pick?.settings ?? runs }

    /// The sidebar lists it: no agent started it, on this server or another, and it isn't a side chat.
    var inSidebar: Bool { parentID == nil }

    /// The agent's process is still there, working or monitoring.
    var busy: Bool { running || monitoring }

    /// It works, or an agent it started does.
    var working: Bool { running || (children?.running ?? 0) > 0 }

    /// Its goal is neither met nor given up.
    var pursuesGoal: Bool { goal?.state == .active }

    /// Its agent ended its turn, and the agents it started work on.
    var waitsOnAgents: Bool { !running && (children?.running ?? 0) > 0 }

    /// Its agent's process is still there, the agents it started work or it goes to another server, so
    /// it can't be archived yet.
    var unfinished: Bool { busy || waitsOnAgents || moving != nil }

    /// What it, or else an agent it started, waits for the user to answer.
    var waitsFor: Ask? { asking ?? (dialogs.isEmpty ? nil : .dialog) ?? children?.waiting.first?.ask }

    var monitoringSince: Double { turnEndedAt ?? updatedAt }

    /// The section it is listed in once it is neither archived nor snoozed.
    var awakeSection: ThreadSection { unfinished && waitsFor == nil && !outOfReach ? .working : .active }

    /// What its list is in order of, the highest first: when it was archived, how soon it wakes,
    /// or else its position. Active threads keep their place when something happens in them.
    var listedAt: Double {
        switch section {
        case .archived, .sleeping: archivedAt ?? 0
        case .snoozed: -(snoozedUntil ?? 0)
        case .active: position
        case .working: workingPosition
        }
    }

    static func listed(_ one: ThreadInfo, before other: ThreadInfo) -> Bool {
        (one.listedAt, one.id) > (other.listedAt, other.id)
    }

    /// Moves a thread in the sidebar's lists only when its place there changed. One that isn't
    /// `inSidebar`, as a thread that gains a parent, leaves them.
    static func relist(
        from before: ThreadInfo?,
        to thread: ThreadInfo?,
        in change: (ThreadSection, (inout [ThreadInfo]) -> Void) -> Void
    ) {
        let before = before.flatMap { $0.inSidebar ? $0 : nil }
        let thread = thread.flatMap { $0.inSidebar ? $0 : nil }
        if let before, let thread, before.section == thread.section, before.listedAt == thread.listedAt {
            change(thread.section) { list in
                guard let index = list.index(of: before) else { return }
                list[index] = thread
            }
            return
        }
        if let before {
            change(before.section) { list in
                guard let index = list.index(of: before) else { return }
                list.remove(at: index)
            }
        }
        if let thread {
            change(thread.section) { $0.insert(thread, at: $0.place(of: thread)) }
        }
    }
}

/// Where a thread goes that isn't on its new server yet.
struct MovingThread: Equatable {
    /// "Moving to workshop once this turn ends".
    let label: String
    /// It is on its way; else it waits for the turn to end.
    let underWay: Bool

    init(json: JSON) {
        label = json.string("label")
        underWay = json.bool("under_way")
    }
}

/// Where a thread went on on another server, or came from: "Moved to workshop", which opens it there.
struct MovedThread: Equatable {
    let label: String
    /// It went on on the other server; else it came from there.
    let to: Bool
    let serverID: String
    let server: String
    let threadID: String

    init(json: JSON) {
        label = json.string("label")
        to = json.bool("to")
        serverID = json.string("server_id")
        server = json.string("server")
        threadID = json.string("thread_id")
    }
}

extension [ThreadInfo] {
    /// Where the thread is, or would go, in a list in the order of `ThreadInfo.listed`.
    func place(of thread: ThreadInfo) -> Int {
        var (low, high) = (0, count)
        while low < high {
            let middle = (low + high) / 2
            if ThreadInfo.listed(self[middle], before: thread) { low = middle + 1 } else { high = middle }
        }
        return low
    }

    func index(of thread: ThreadInfo) -> Int? {
        let place = place(of: thread)
        return place < count && self[place].id == thread.id ? place : nil
    }
}

/// The part of the sidebar a thread is listed in.
enum ThreadSection: String {
    case active
    case working
    case snoozed
    case archived
    /// The bots that sleep. No thread is ever in it.
    case sleeping

    var title: String {
        switch self {
        case .active: "Active"
        case .working: "Working"
        case .snoozed: "Snoozed"
        case .archived: "Archived"
        case .sleeping: "Resting"
        }
    }

    /// None for the active threads, which are the sidebar's own.
    var symbol: Symbol? {
        switch self {
        case .active: nil
        case .working: .circleDashed
        case .snoozed: .alarmClock
        case .archived: .archive
        case .sleeping: .moon
        }
    }
}

/// Why a thread's agent stopped before it finished.
/// What a tool call that waits for the user asks of them.
enum Ask: String {
    case approval
    case question
    case plan
    /// A dialog on the server's screen, which only the client's user can answer.
    case dialog

    var word: String {
        switch self {
        case .approval: "Approval"
        case .question: "Question"
        case .plan: "Plan"
        case .dialog: "Dialog"
        }
    }

    /// What a thread is said to do while it waits.
    var phrase: String {
        switch self {
        case .approval: "needs approval"
        case .question: "has a question"
        case .plan: "has a plan"
        case .dialog: "waits on a dialog"
        }
    }

    var symbol: Symbol {
        switch self {
        case .approval: .shield
        case .question: .messageCircleQuestionMark
        case .plan: .clipboardList
        case .dialog: .appWindow
        }
    }

    /// What the transcript says while the agent waits for it.
    var waiting: String {
        switch self {
        case .approval: "Waiting for your approval"
        case .question: "Waiting for your answer"
        case .plan: "Waiting for you to review the plan"
        case .dialog: "Waiting on a dialog on the screen"
        }
    }
}

/// The goal a thread's agent works towards, in the core's words.
struct ThreadGoal: Equatable {
    enum State: String {
        case active, met, failed
    }

    let state: State
    let title: String
    /// The goal on one line, or why it can't be met.
    let text: String
    /// All of the goal, and what the last check found.
    let detail: String
    let action: String
    let actionHelp: String
    /// What clearing it does, which the user is asked about first. Nil once it ended.
    let consequence: String?

    init?(json: JSON) {
        guard let state = State(rawValue: json.string("state")) else { return nil }
        self.state = state
        title = json.string("title")
        text = json.string("text")
        detail = json.string("detail")
        action = json.string("action")
        actionHelp = json.string("action_help")
        consequence = json.optionalString("consequence")
    }
}

/// A system dialog on a server's screen, such as the keychain asking for a password.
struct ScreenDialog: Equatable, Identifiable {
    let id: String
    /// What it says, when the server could read it.
    let text: String?
    /// Where it is, in parts of the screen's width and height from its top left corner.
    let area: CGRect

    init(json: JSON) {
        id = json.string("id")
        text = json.optionalString("text")
        let area = json.object("area") ?? [:]
        self.area = CGRect(x: area.double("x"), y: area.double("y"), width: area.double("width"), height: area.double("height"))
    }
}

enum Interruption: Equatable {
    /// The agent reached its usage limit. `resetsAt` is when it resets, when the agent said; with
    /// `continues` the thread goes on by itself then.
    case limit(resetsAt: Double?, continues: Bool)
    /// The server restarted while the agent worked.
    case restart

    init?(json: JSON) {
        switch json.string("kind") {
        case "limit": self = .limit(resetsAt: json.optionalDouble("resets_at"), continues: json.bool("continues"))
        case "restart": self = .restart
        default: return nil
        }
    }

    /// What a thread's status says of it.
    var word: String {
        switch self {
        case .limit: "Limited"
        case .restart: "Interrupted"
        }
    }

    var title: String {
        switch self {
        case .limit: "Usage limit reached"
        case .restart: "Interrupted"
        }
    }

    var symbol: Symbol {
        switch self {
        case .limit: .clock
        case .restart: .refreshCw
        }
    }

    /// When the thread goes on, or what it waits for to be continued.
    func detail(now: Double = Date().timeIntervalSince1970) -> String {
        switch self {
        case .restart: "Server restarted before agent finished"
        case .limit(let resetsAt?, let continues) where resetsAt > now:
            continues ? "Continues at \(Time.stamp(resetsAt))" : "Resets at \(Time.stamp(resetsAt))"
        case .limit(_?, true): "Continues in a moment"
        case .limit(_?, false): "The limit has reset"
        case .limit(nil, _): "Reset time unknown"
        }
    }
}

struct Activity: Equatable {
    var running = false
    var monitoring = false
    var thinking = false
    /// The agent is making its conversation shorter to go on with it.
    var compacting = false
    /// When the compaction that runs began. Nil from a server too old to say.
    var compactingSince: Double?
    /// How many agents it has started that still work.
    var agents = 0
    var startedAt: Double?
    /// The tool calls the running turn waits with until they are allowed or refused.
    var approvals: [Approval] = []
    /// The messages that wait for the agent to take them.
    var queued: [QueuedMessage] = []
    var context: ContextFill?
    /// Its server is out of reach: this is what the agent did when the client last reached it.
    var outOfReach = false

    var busy: Bool { running || monitoring }

    /// When what the working line names began: the compaction while one runs, and otherwise the turn.
    var workingSince: Double? { compacting ? compactingSince : startedAt }

    init() {}

    /// What the thread list says the agent does, until the thread's server says more.
    init(thread: ThreadInfo) {
        running = thread.running
        monitoring = thread.monitoring
        outOfReach = thread.outOfReach
    }

    init(json: JSON, waiting: [JSON], context: JSON?, outOfReach: Bool) {
        self.context = context.map(ContextFill.init(json:))
        self.outOfReach = outOfReach
        running = json.bool("running")
        monitoring = json.bool("monitoring")
        thinking = json.bool("thinking")
        compacting = json.bool("compacting")
        compactingSince = json.optionalDouble("compacting_since")
        agents = json.int("agents")
        startedAt = json.optionalDouble("started_at")
        approvals = waiting.map { Approval(json: $0) }
        // What the agent is told of the agents it started isn't the user's to send or take back.
        queued = json.objects("queued").filter { $0["notice"] == nil }.map { QueuedMessage(json: $0) }
    }
}

/// How much of its context window the thread's agent session takes.
struct ContextFill: Equatable {
    /// "22.7K".
    let tokens: String
    /// "200K", when the window is known.
    let window: String?
    /// Between 0 and 100, when the window is known.
    let usedPercent: Double?
    /// "11%", "<1%", when the window is known.
    let used: String?
    let tone: LimitsReport.Window.Tone

    /// A thread whose agent has no session yet: an empty bar.
    static let empty = ContextFill(tokens: "Empty until first reply", window: nil, usedPercent: 0, used: nil, tone: .success)

    init(tokens: String, window: String?, usedPercent: Double?, used: String?, tone: LimitsReport.Window.Tone) {
        self.tokens = tokens
        self.window = window
        self.usedPercent = usedPercent
        self.used = used
        self.tone = tone
    }

    init(json: JSON) {
        tokens = json.string("tokens")
        window = json.optionalString("window")
        usedPercent = json.optionalDouble("used_percent")
        used = json.optionalString("used")
        tone = LimitsReport.Window.Tone(rawValue: json.string("tone")) ?? .success
    }
}

/// How an agent is doing, which the dot on its avatar shows.
enum AgentState: String {
    /// `limited`: it reached its account's usage limit, and waits for the limit to reset.
    case working, waiting, limited, done, failed, stopped

    /// Its word is in its colour: one that is done or works says so quietly.
    var flagged: Bool { self == .waiting || self == .limited || self == .failed || self == .stopped }
}

/// The agents a thread's agent started, and theirs, as the thread shows them.
struct ThreadChildren: Equatable {
    struct Waiting: Equatable {
        let threadID: String
        let title: String
        let ask: Ask
    }

    let running: Int
    /// The agents of the first few that work, whose avatars stand side by side.
    let working: [Agent]
    /// Those that wait for the user, the one that has waited longest first.
    let waiting: [Waiting]
    /// "Run greet.py needs your approval", "2 agents need you".
    let waitingText: String?
    /// "1 agent", "3 agents", which the agents strip says "working" after.
    let runningCount: String?
    /// "1 agent working", "3 agents working", while they work.
    let runningText: String?
    /// "Stop 1 Agent?", "Stop 3 Agents?", while they work.
    let stopQuestion: String?
    /// A side chat of the thread works.
    let sideChatsWork: Bool

    init(json: JSON) {
        running = json.int("running")
        working = json.strings("working").compactMap(Agent.init(rawValue:))
        waiting = json.objects("waiting").map {
            Waiting(threadID: $0.string("thread_id"), title: $0.string("title"), ask: Ask(rawValue: $0.string("ask")) ?? .approval)
        }
        waitingText = json.optionalString("waiting_text")
        runningCount = json.optionalString("running_count")
        runningText = json.optionalString("running_text")
        stopQuestion = json.optionalString("stop_question")
        sideChatsWork = json.bool("side_chats_work")
    }
}

/// A stop that asks first, since it ends the agents the thread started.
struct StopQuestion: Identifiable {
    let threadID: String
    let question: String

    var id: String { threadID }

    func confirmation(_ store: AppStore) -> Confirmation {
        Confirmation(
            title: question, message: "What they did so far stays in their threads.",
            answers: [Answer(title: "Stop", variant: .danger) { store.stopNow(threadID: threadID) }]
        )
    }
}

/// Clearing a goal the agent hasn't reached, which asks first.
struct ClearGoalQuestion: Identifiable {
    let threadID: String
    let consequence: String

    var id: String { threadID }

    func confirmation(_ store: AppStore) -> Confirmation {
        Confirmation(
            title: "Clear the Goal?", message: consequence,
            answers: [Answer(title: "Clear", variant: .danger) { store.clearGoalNow(threadID: threadID) }]
        )
    }
}

/// How an agent's CLI stands on a server: its version, its newest release and what updates it.
struct AgentRelease: Equatable, Identifiable {
    let agent: Agent
    /// Nil when it isn't installed there.
    let version: String?
    let latest: String?
    /// What updates it, or installs it when it isn't installed. Nil when the server can't tell how
    /// it was installed, or is too old to update agents.
    let updateCommand: String?
    let update: Update?

    enum Update: Equatable {
        case running
        case failed(String)
    }

    var id: Agent { agent }

    init?(json: JSON) {
        guard let agent = Agent(rawValue: json.string("agent")) else { return nil }
        self.agent = agent
        version = json.optionalString("version")
        latest = json.optionalString("latest")
        updateCommand = json.optionalString("update_command")
        update = json.object("update").map { update in
            update.string("state") == "failed" ? .failed(update.string("message")) : .running
        }
    }

    /// Whether a newer release is out than the one installed.
    var behind: Bool {
        guard let version else { return false }
        return Version.isOlder(version, than: latest)
    }

    var updating: Bool { update == .running }

    var failure: String? {
        guard case .failed(let message) = update else { return nil }
        return message
    }
}

/// An agent the thread's agent started. What it did is a transcript of its own, or a thread of
/// its own when it was started through your server.
struct AgentInfo: Equatable, Identifiable {
    /// The tool call that started it.
    let id: String
    /// The agent that started it, when the thread's own didn't.
    let parent: String?
    let title: String
    let kind: String?
    let status: ToolContent.Status
    let state: AgentState
    /// Whether it is listed under the previous agents: it and every agent of its family ended.
    let previous: Bool
    /// "Working", "Needs approval", "Failed".
    let label: String
    /// What it is doing now, or what it reported once it has ended.
    let detail: String
    let startedAt: Double
    let durationMs: Int?
    /// How much of its context it takes.
    let tokens: Int?
    /// What it has spent, when it was started through your server.
    let costUSD: Double?
    /// The thread it works in, when it was started through your server.
    let threadID: String?
    /// The agent it runs as, whose logo it shows, when that is known.
    let agent: Agent?
    /// The model's short name, "Opus 5.5".
    let model: String?
    /// The account's name, when its agent has more than one.
    let account: String?
    /// It runs through the account's gateway.
    let gateway: Bool
    /// It is pinned to the gateway's account it names.
    let pinned: Bool
    /// The other server its thread is on, by id, and its name.
    let serverID: String?
    let server: String?
    /// The bot that answered what it was asked, whose face it shows and whose chat it opens.
    let bot: GroupFace?

    init(json: JSON) {
        let number = { (key: String) in (json[key] as? NSNumber)?.intValue }
        id = json.string("id")
        parent = json.optionalString("parent")
        title = json.string("title")
        kind = json.optionalString("kind")
        status = ToolContent.Status(rawValue: json.string("status")) ?? .succeeded
        state = AgentState(rawValue: json.string("state")) ?? .done
        previous = json.bool("previous")
        label = json.string("label")
        detail = json.string("detail")
        startedAt = json.double("started_at")
        durationMs = number("duration_ms")
        tokens = number("tokens")
        costUSD = json.optionalDouble("cost_usd")
        threadID = json.optionalString("thread_id")
        agent = json.optionalString("agent").flatMap(Agent.init(rawValue:))
        model = json.optionalString("model")
        account = json.optionalString("account")
        gateway = json.bool("gateway")
        pinned = json.bool("pinned")
        serverID = json.optionalString("server_id")
        server = json.optionalString("server")
        bot = json.object("bot").map(GroupFace.init(json:))
    }

    var working: Bool { status == .running }

    /// "21K context · $4.2", as far as each is known.
    var usage: String? {
        let parts = [tokens.map { "\($0.abbreviated) context" }, costUSD.map(SpendingView.cost)].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}

/// A message sent while the agent was working. The transcript shows it as its last rows until
/// the agent takes it.
struct QueuedMessage: Equatable, Identifiable {
    let id: String
    let text: String
    /// The files attached to it, as paths on the server.
    let attachments: [String]
    /// The images and videos among them, by their path.
    let media: [String: AttachedFile]
    /// What the user picked to answer it.
    let runsWith: RunSettings?

    init(json: JSON) {
        id = json.string("id")
        runsWith = json.object("runs_with").map(RunSettings.init(json:))
        text = json.string("text")
        attachments = json.strings("attachments")
        let shown = json.objects("media").filter { !$0.bool("file") }.map { media in
            let file = AttachedFile(name: "", media: media.string("id"), video: media.bool("video"), poster: media.optionalString("poster"))
            return (media.string("src"), file)
        }
        media = Dictionary(shown, uniquingKeysWith: { first, _ in first })
    }
}

/// A file attached to a message, as the transcript shows it. An image or a video names the file
/// the core has it under, and a video the image that stands for it until it plays. Any other file
/// the core has is one to download.
struct AttachedFile: Equatable, Codable {
    let name: String
    let media: String?
    let video: Bool
    let poster: String?
    var file = false
    var size: Int64 = 0

    /// Shown as a tile with its picture, not by its name.
    var pictured: Bool { media != nil && !file }

    /// The image a tile of it shows.
    var picture: String? { video ? poster : media }

    /// The file to download, when its server kept it.
    var download: SentFile? {
        guard file, let media else { return nil }
        return SentFile(id: media, bytes: size, alt: "", name: name)
    }
}

extension AttachedFile {
    init(json: JSON) {
        self.init(
            name: json.string("name"), media: json.optionalString("media"), video: json.bool("video"), poster: json.optionalString("poster"),
            file: json.bool("file"), size: (json["size"] as? NSNumber)?.int64Value ?? 0
        )
    }
}

/// A file in the composer: on its way to the server, or there and ready to be sent.
struct Attachment: Equatable, Identifiable {
    enum State: Equatable {
        /// Picked, and on its way to a file the client can read, as the photo library writes it.
        case preparing
        case uploading(Double)
        case ready
        case failed(String)
    }

    let id: String
    /// Where it is on this Mac. A file that came back from a queued message is only on its server.
    var file: URL?
    var name: String
    var bytes: Int64?
    let video: Bool
    /// Shown as a tile with its picture, not by its name.
    let pictured: Bool
    var serverID: String
    var state: State
    /// Where it is on the server, once it is there.
    var path: String?
    var media: String?
    var poster: String?
    /// What it was marked up from, to be marked up again.
    var markup: SavedMarkup?

    init(file: URL, serverID: String) {
        id = UUID().uuidString
        self.file = file
        name = file.lastPathComponent
        bytes = (try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize).map(Int64.init)
        let type = UTType(filenameExtension: file.pathExtension)
        video = type?.conforms(to: .movie) == true
        pictured = video || type?.conforms(to: .image) == true
        self.serverID = serverID
        state = .uploading(0)
    }

    init(preparing video: Bool, serverID: String) {
        id = UUID().uuidString
        file = nil
        name = video ? "Video" : "Photo"
        bytes = nil
        self.video = video
        pictured = true
        self.serverID = serverID
        state = .preparing
    }

    mutating func prepared(_ file: URL) {
        self.file = file
        name = file.lastPathComponent
        bytes = (try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize).map(Int64.init)
        state = .uploading(0)
    }

    init(path: String, shown: AttachedFile?, serverID: String) {
        let shown = shown.flatMap { $0.pictured ? $0 : nil }
        id = UUID().uuidString
        file = nil
        name = CoreBridge.pathName(path)
        bytes = nil
        video = shown?.video == true
        pictured = shown != nil
        self.serverID = serverID
        state = .ready
        self.path = path
        media = shown?.media
        poster = shown?.poster
    }

    /// The name its marks count it by. The photo library names a picked one only once it is written.
    var markedName: String {
        guard state == .preparing else { return name }
        return video ? "video.mov" : "photo.jpg"
    }

    var attached: AttachedFile {
        AttachedFile(name: name, media: media, video: media != nil && video, poster: poster)
    }

    var viewed: ViewedMedia? {
        if let file { return ViewedMedia(name: name, video: video, source: .file(file), attachment: id) }
        return media.map { ViewedMedia(name: name, video: video, source: .media($0), attachment: id) }
    }

    /// Its extension, as "PDF", when it has one.
    var kind: String? {
        let kind = (name as NSString).pathExtension.uppercased()
        return kind.isEmpty ? nil : kind
    }

    /// Its name, and its size when it is known.
    var summary: String {
        guard let bytes else { return name }
        return "\(name), \(ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file))"
    }
}

/// An image or a video the viewer shows: a file on this Mac, or one the core has or fetches.
struct ViewedMedia: Equatable {
    enum Source: Equatable {
        case file(URL)
        case media(String)
    }

    let name: String
    let video: Bool
    let source: Source
    /// The composer's attachment it is, which marking it up replaces.
    var attachment: String?
    /// An SVG's size as its row shows it, which the viewer opens it at, enlarged from its own size
    /// when that is smaller.
    var drawnSize: CGSize?
    /// Its size in pixels, when its row was told it.
    var pixels: CGSize?
    /// The row of the open thread it is shown in, for the viewer to offer Show in Chat.
    var shownIn: ShownIn?
}

/// Where in the open thread an image or a video is shown: the row, and that row's item.
struct ShownIn: Equatable {
    let item: String
    let row: String
}

extension ViewedMedia {
    /// Its size in pixels, for the viewer to open it at at once: as its row was told, or else as
    /// learned when its thumbnail was decoded.
    var knownPixels: CGSize? {
        if let pixels { return pixels }
        return switch source {
        case .file(let url): Pictures.pixels(url.path)
        case .media(let id): Pictures.pixels(id)
        }
    }

    /// Whether it is the same image or video shown in the same row, whatever else is known of it.
    func isSame(as other: ViewedMedia) -> Bool {
        source == other.source && shownIn == other.shownIn
    }

    /// What a view of it is kept by, so that it is made again only for another one.
    var identity: String {
        switch source {
        case .file(let url): "file:\(url.path)"
        case .media(let id): "\(shownIn?.row ?? "")/\(id)"
        }
    }
}

/// What the viewer has open: the images and videos of the composer, of one message or of a whole
/// thread, the oldest first, and which of them is shown.
struct Viewing: Equatable {
    private(set) var items: [ViewedMedia]
    /// How many there are on either side of `items`, which aren't loaded yet.
    private(set) var older = 0
    private(set) var newer = 0
    /// Which it shows, among all of them.
    private(set) var index: Int
    /// The thread it was opened from, and the list of its images and videos it goes through, once
    /// it does.
    let threadID: String?
    private(set) var list: ThreadMedia.List?

    init(items: [ViewedMedia], index: Int, threadID: String? = nil) {
        (self.items, self.index, self.threadID) = (items, index, threadID)
    }

    /// The thread's image or video among all of them.
    init?(_ id: GalleryMedia.ID, in media: ThreadMedia, of threadID: String) {
        guard let place = media.items.firstIndex(where: { $0.id == id }) else { return nil }
        self.init(items: media.items.map(\.viewed), index: media.older + place, threadID: threadID)
        (older, newer, list) = (media.older, media.newer, .tab)
    }

    var count: Int { older + items.count + newer }
    var item: ViewedMedia? { item(at: index) }
    /// The places of those that are loaded.
    var loaded: Range<Int> { older..<(older + items.count) }
    /// Whether it goes from the newest to the oldest, as the Media tab shows them.
    var newestFirst: Bool { list == .tab }
    /// Where the one shown comes as the viewer goes through them.
    var position: Int { position(of: index) }

    func position(of place: Int) -> Int { newestFirst ? count - 1 - place : place }

    func item(at index: Int) -> ViewedMedia? {
        loaded.contains(index) ? items[index - older] : nil
    }

    /// Goes `step` further through them, around the ends. Gives whether it is loaded.
    mutating func go(_ step: Int) -> Bool {
        guard count > 0 else { return false }
        let to = (index + (newestFirst ? -step : step) % count + count) % count
        guard loaded.contains(to) else { return false }
        index = to
        return true
    }

    /// How many more are loaded before the one shown, and after it.
    var left: (older: Int, newer: Int) { (index - loaded.lowerBound, loaded.upperBound - 1 - index) }

    /// Takes what the core has loaded of the thread now, and stays on what is shown wherever it now
    /// is. Once that is gone, it shows what took its place. One that isn't among them stays alone.
    mutating func take(_ media: ThreadMedia, from list: ThreadMedia.List) {
        let all = media.items.map(\.viewed)
        let shown = item
        let near = self.list == nil ? nil : index - media.older
        guard let shown, let place = Self.place(of: shown, in: all, near: near) else {
            guard self.list != nil else { return }
            (items, older, newer) = (all, media.older, media.newer)
            index = min(max(index, loaded.lowerBound), max(loaded.upperBound - 1, 0))
            return
        }
        (items, older, newer, self.list) = (all, media.older, media.newer, list)
        index = older + place
        items[place] = shown
    }

    /// A message can show the same file twice, so where it was comes first.
    private static func place(of media: ViewedMedia, in all: [ViewedMedia], near index: Int?) -> Int? {
        if let index, all.indices.contains(index), all[index].isSame(as: media) { return index }
        return all.firstIndex { $0.isSame(as: media) }
            ?? all.firstIndex { $0.source == media.source && $0.shownIn?.item == media.shownIn?.item }
    }
}

/// A tool call the turn waits with until the user has answered it.
struct Approval: Equatable, Identifiable {
    let id: String
    /// What is asked for: the tool, or what to do with a plan.
    let title: String
    /// What the tool acts on: the whole command, the file.
    let target: String
    /// The target set in its colours.
    let typesetTarget: NSAttributedString
    let symbol: Symbol
    let ask: Ask
    /// What the buttons that allow and refuse it say.
    let allowLabel: String
    let refuseLabel: String
    /// The questions the agent asks with it; allowing it takes an answer to each.
    let questions: [Question]
    /// The agent asks to link its server to another, or to move its thread to one.
    let card: ApprovalCard?

    init(json: JSON) {
        id = json.string("id")
        title = json.string("title")
        target = json.string("target")
        typesetTarget = Typesetter.command(target, spans: json["spans"] as? [NSNumber] ?? [])
        symbol = ToolContent.symbol(for: json.string("icon"))
        ask = Ask(rawValue: json.string("ask")) ?? .approval
        allowLabel = json.string("allow")
        refuseLabel = json.string("refuse")
        questions = json.objects("questions").map { Question(json: $0) }
        card = json.object("card").flatMap(ApprovalCard.init(json:))
    }
}

/// What an ask the server makes for its agent is about, which a card of its own answers.
enum ApprovalCard: Equatable {
    case link(LinkAsk)
    case move(MoveAsk)

    init?(json: JSON) {
        switch json.string("kind") {
        case "link": self = .link(LinkAsk(json: json))
        case "move": self = .move(MoveAsk(json: json))
        default: return nil
        }
    }
}

/// The agent asks to let its server, `from`, command `to`: both ways, or one way.
struct LinkAsk: Equatable {
    struct Choice: Equatable, Identifiable {
        /// What `answer_link` takes: "both" or "one_way".
        let direction: String
        /// "studio ⇄ workshop".
        let label: String
        /// "Each controls the other".
        let detail: String

        var id: String { direction }
    }

    let from: String
    let fromName: String
    let to: String
    let toName: String
    let reason: String?
    let choices: [Choice]

    init(json: JSON) {
        from = json.string("from")
        fromName = json.string("from_name")
        to = json.string("to")
        toName = json.string("to_name")
        reason = json.optionalString("reason")
        choices = json.objects("choices").map { Choice(direction: $0.string("direction"), label: $0.string("label"), detail: $0.string("detail")) }
    }
}

/// The agent asks to move its thread from `from` to `to`, linking them first when `linksFirst` says so.
struct MoveAsk: Equatable {
    let from: String
    let fromName: String
    let to: String
    let toName: String
    let reason: String?
    let linksFirst: String?

    init(json: JSON) {
        from = json.string("from")
        fromName = json.string("from_name")
        to = json.string("to")
        toName = json.string("to_name")
        reason = json.optionalString("reason")
        linksFirst = json.optionalString("links_first")
    }
}

struct Question: Equatable, Identifiable {
    struct Choice: Equatable, Identifiable {
        let label: String
        let detail: String
        /// The agent suggests it.
        let recommended: Bool

        var id: String { label }
    }

    /// A word or two that says what it is about.
    let header: String
    let text: String
    let options: [Choice]
    /// More than one option can be chosen.
    let multiple: Bool

    var id: String { text }

    init(json: JSON) {
        header = json.string("header")
        text = json.string("text")
        options = json.objects("options").map { Choice(label: $0.string("label"), detail: $0.string("detail"), recommended: $0.bool("recommended")) }
        multiple = json.bool("multiple")
    }
}

/// A command to run on a server's machine, with its colours as the core's `[start, length, palette
/// index]` spans.
struct InstallCommand: Sendable, Equatable {
    let command: String
    let spans: [Int]

    init(command: String, spans: [Int]) {
        self.command = command
        self.spans = spans
    }

    init(json: JSON) {
        command = json.string("command")
        spans = (json["spans"] as? [NSNumber] ?? []).map(\.intValue)
    }
}

/// The systems a server's install command is written for.
enum ServerSystem: CaseIterable {
    case unix
    case windows

    var label: String {
        switch self {
        case .unix: "Linux & macOS"
        case .windows: "Windows"
        }
    }
}

/// An update a server can't install itself, which the command installs on its machine.
struct UpdateByHand: Identifiable {
    let serverID: String
    let message: String
    let install: InstallCommand

    var id: String { serverID }
}

struct EnrollToken {
    let command: String
    let expiresAt: Double
    /// The command's colours, as the core's `[start, length, palette index]` spans.
    let spans: [Int]
    /// The same command for a Windows server, in PowerShell.
    let windows: InstallCommand?

    init(json: JSON) {
        command = json.string("command")
        expiresAt = json.double("expires_at")
        spans = (json["spans"] as? [NSNumber] ?? []).map(\.intValue)
        windows = json.object("windows").map(InstallCommand.init(json:))
    }

    /// The command to run on a server of this system.
    func install(on system: ServerSystem) -> InstallCommand {
        if system == .windows, let windows { return windows }
        return InstallCommand(command: command, spans: spans)
    }

    func isExpired(at date: Date) -> Bool {
        expiresAt <= date.timeIntervalSince1970
    }

    /// How long the command still works, as "14:59".
    func timeLeft(at date: Date) -> String {
        let seconds = max(0, Int((expiresAt - date.timeIntervalSince1970).rounded(.up)))
        return String(format: "%d:%02d", seconds / 60, seconds % 60)
    }
}

enum GitHubState: String {
    case ready
    case signedOut = "signed_out"
    case missing
}


struct Repo: Equatable {
    /// `owner/name`.
    let name: String
    let description: String?
    let isPrivate: Bool
    private let lowercasedName: String
    private let lowercasedRepoName: Substring
    private let lowercasedDescription: String

    init(json: JSON) {
        name = json.string("name")
        description = json.optionalString("description")
        isPrivate = json.bool("private")
        lowercasedName = name.lowercased()
        lowercasedRepoName = lowercasedName.split(separator: "/", maxSplits: 1).last ?? Substring(lowercasedName)
        lowercasedDescription = description?.lowercased() ?? ""
    }

    /// How well it answers a lowercased search, the best at 0: the name after the owner
    /// starting with it, then the whole name, then the name holding it, then the description.
    func rank(_ search: String) -> Int? {
        if lowercasedRepoName.hasPrefix(search) { return 0 }
        if lowercasedName.hasPrefix(search) { return 1 }
        if lowercasedName.contains(search) { return 2 }
        if lowercasedDescription.contains(search) { return 3 }
        return nil
    }
}

/// The folders of a server under the path typed in the panel.
struct FolderListing {
    struct Folder {
        let name: String
        let path: String
        /// What to type to look inside it.
        let typed: String
    }

    let path: String
    let typed: String
    let parent: String?
    let folders: [Folder]

    init(json: JSON) {
        path = json.string("path")
        typed = json.string("typed")
        parent = json.optionalString("parent")
        folders = json.objects("folders").map { Folder(name: $0.string("name"), path: $0.string("path"), typed: $0.string("typed")) }
    }
}

/// An image in a project's folder that can be its icon.
struct ProjectImage {
    let name: String
    /// The folder it is in, inside the project's. Empty at its top.
    let folder: String
    let path: String
    /// Its path inside the project's folder.
    var inside: String { folder.isEmpty ? name : "\(folder)/\(name)" }

    init(json: JSON) {
        name = json.string("name")
        folder = json.string("folder")
        path = json.string("path")
    }
}

extension Int {
    /// "820", "1.5K", "45.7M", "123B", "1.2T": at most three significant digits.
    var abbreviated: String {
        let units = ["", "K", "M", "B", "T"]
        var value = Double(magnitude)
        var unit = 0
        while value >= 999.5 && unit < units.count - 1 {
            value /= 1000
            unit += 1
        }
        let decimals = unit == 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2
        var digits = String(format: "%.\(decimals)f", value)
        if decimals > 0 {
            while digits.hasSuffix("0") { digits.removeLast() }
            if digits.hasSuffix(".") { digits.removeLast() }
        }
        return (self < 0 ? "-" : "") + digits + units[unit]
    }
}

extension String {
    /// Its first letter a capital, as what follows a dot starts: "Just now".
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}

enum Time {
    /// The next whole second, on which every clock that counts seconds ticks, so that they are all
    /// redrawn at once instead of each on its own.
    static var nextSecond: Date { Date(timeIntervalSinceReferenceDate: Date().timeIntervalSinceReferenceDate.rounded(.down) + 1) }

    /// A timer on the main run loop that fires on every whole second.
    static func everySecond(_ tick: @escaping (Timer) -> Void) -> Timer {
        let timer = Timer(fire: nextSecond, interval: 1, repeats: true, block: tick)
        RunLoop.main.add(timer, forMode: .common)
        return timer
    }

    /// "now", "5m", "3h", "2d": how long ago, as short as a sidebar needs.
    static func ago(_ timestamp: Double, now: Double = Date().timeIntervalSince1970) -> String {
        let seconds = max(0, now - timestamp)
        if seconds < 60 { return "now" }
        if seconds < 3600 { return "\(Int(seconds / 60))m" }
        if seconds < 86400 { return "\(Int(seconds / 3600))h" }
        return "\(Int(seconds / 86400))d"
    }

    /// "5m", "3h", "2d": how long until then, rounded up, as short as a sidebar needs.
    static func left(_ timestamp: Double, now: Double = Date().timeIntervalSince1970) -> String {
        let seconds = max(0, timestamp - now)
        if seconds < 60 { return "now" }
        if seconds < 3600 { return "\(Int((seconds / 60).rounded(.up)))m" }
        if seconds < 86400 { return "\(Int((seconds / 3600).rounded(.up)))h" }
        return "\(Int((seconds / 86400).rounded(.up)))d"
    }

    /// The time of day alone, as a chat's bubble shows when it was sent.
    static func clock(_ timestamp: Double) -> String {
        Date(timeIntervalSince1970: timestamp).formatted(date: .omitted, time: .shortened)
    }

    /// The time of day, with the date before it when that isn't today.
    static func stamp(_ timestamp: Double) -> String {
        let date = Date(timeIntervalSince1970: timestamp)
        let today = Calendar.current.isDateInToday(date)
        return date.formatted(date: today ? .omitted : .abbreviated, time: .shortened)
    }

    /// "850ms", "12s", "3m 05s", "1h 02m".
    static func duration(milliseconds: Int) -> String {
        if milliseconds < 1000 { return "\(milliseconds)ms" }
        let seconds = milliseconds / 1000
        if seconds < 60 { return "\(seconds)s" }
        return Self.minutes(seconds)
    }

    /// "3m 05s", "1h 02m": the second unit always takes two digits, so a timer doesn't jump.
    private static func minutes(_ seconds: Int) -> String {
        if seconds < 3600 { return "\(seconds / 60)m \(String(format: "%02d", seconds % 60))s" }
        return "\(seconds / 3600)h \(String(format: "%02d", seconds % 3600 / 60))m"
    }

    /// A running timer: "5s", "12m 03s", "1h 03m".
    static func elapsed(since timestamp: Double, now: Double = Date().timeIntervalSince1970) -> String {
        let seconds = max(0, Int(now - timestamp))
        if seconds < 60 { return "\(seconds)s" }
        return Self.minutes(seconds)
    }
}

/// What the agents spent on the account's servers in a stretch of time, as the core added it up.
struct UsageReport {
    struct Series: Identifiable {
        let agent: Agent
        let costUSD: Double
        let tokens: Int
        let costPoints: [Double]
        let tokenPoints: [Double]
        /// Every shape its total and its points take in dollars and in tokens, which the legend keeps the room of.
        let costShapes: [String]
        let tokenShapes: [String]

        var id: Agent { agent }
    }

    /// A model, a project, a server, an account or a kind of token, and its part of the whole.
    struct Line: Identifiable {
        let name: String
        let agent: Agent?
        /// The server of a server's, a project's or an account's line.
        let serverID: String?
        /// The project's server, when more than one server spent.
        let server: String?
        let tokens: Int
        let costUSD: Double?
        let share: Double
        /// An account that runs through the gateway, which its symbol after the name says.
        let gateway: Bool

        var id: String { "\(agent?.rawValue ?? "")/\(serverID ?? "")/\(name)" }
    }

    /// Only the period's points, while the servers are asked.
    let loading: Bool
    let costUSD: Double
    let tokens: Int
    let unpricedTokens: Int
    let cacheSavingsUSD: Double
    /// The part that went into writing titles, branch names, commit messages and pull requests.
    let writingCostUSD: Double
    let writingTokens: Int
    let starts: [Date]
    /// The time of each start as the legend says it when pointed at: "Wed 5 PM" or "Wed, Nov 11".
    let pointedLabels: [String]
    /// Every shape those take, their digits as zeros.
    let pointedShapes: [String]
    let agents: [Series]
    let kinds: [Line]
    let models: [Line]
    let projects: [Line]
    let servers: [Line]
    /// The agents' accounts, only when an agent has more than one on a server.
    let accounts: [Line]

    init(json: JSON) {
        loading = json.bool("loading")
        costUSD = json.double("cost_usd")
        tokens = json.int("tokens")
        unpricedTokens = json.int("unpriced_tokens")
        cacheSavingsUSD = json.double("cache_savings_usd")
        writingCostUSD = json.double("writing_cost_usd")
        writingTokens = json.int("writing_tokens")
        starts = (json["starts"] as? [NSNumber] ?? []).map { Date(timeIntervalSince1970: $0.doubleValue) }
        let hourly = starts.count > 1 && starts[1].timeIntervalSince(starts[0]) < 86_400
        pointedLabels = starts.map {
            hourly ? $0.formatted(.dateTime.weekday().hour()) : $0.formatted(.dateTime.weekday().month(.abbreviated).day())
        }
        pointedShapes = pointedLabels.shapes
        agents = json.objects("agents").map { series in
            let points = { (key: String) in (series[key] as? [NSNumber] ?? []).map(\.doubleValue) }
            let (costUSD, tokens) = (series.double("cost_usd"), series.int("tokens"))
            let (costPoints, tokenPoints) = (points("cost_points"), points("token_points"))
            return Series(
                agent: Agent(rawValue: series.string("agent")) ?? .claude, costUSD: costUSD, tokens: tokens,
                costPoints: costPoints, tokenPoints: tokenPoints,
                costShapes: ([costUSD] + costPoints).map(SpendingView.cost).shapes,
                tokenShapes: ([tokens] + tokenPoints.map { Int($0) }).map(SpendingView.count).shapes)
        }
        let line = { (line: JSON, share: Double?) in
            Line(
                name: line.string("name"), agent: line.optionalString("agent").flatMap(Agent.init(rawValue:)),
                serverID: line.optionalString("server_id"), server: line.optionalString("server"), tokens: line.int("tokens"),
                costUSD: line.optionalDouble("cost_usd"),
                share: share ?? line.double("share"), gateway: line.bool("gateway"))
        }
        let (cost, tokens) = (costUSD, tokens)
        kinds = json.objects("kinds").map { kind in
            let share = cost > 0 ? kind.double("cost_usd") / cost : Double(kind.int("tokens")) / Double(max(tokens, 1))
            return line(kind, share)
        }
        models = json.objects("models").map { line($0, nil) }
        projects = json.objects("projects").map { line($0, nil) }
        servers = json.objects("servers").map { line($0, nil) }
        accounts = json.objects("accounts").map { line($0, nil) }
    }
}

/// How much of their plans the agents' accounts have used: a section for each account, a row for
/// each of its windows, and what kept a server from saying.
struct LimitsReport {
    struct Section: Identifiable {
        let agent: Agent
        /// The account's name on the server.
        let name: String?
        /// Who is signed in.
        let account: String?
        let plan: String?
        let serverIDs: [String]
        let servers: [String]
        let windows: [Window]
        /// Why there are no windows.
        let note: String?
        /// One of the gateway's accounts, which may be signed in on `servers` too.
        let gateway: Bool
        let resets: LimitResets?

        var id: String { "\(agent.rawValue)/\(name ?? "")/\(account ?? serverIDs.joined(separator: ","))/\(note ?? "")" }
    }

    struct Window: Identifiable, Equatable {
        enum Pace: String {
            case limited, ahead, on, under
        }

        enum Tone: String {
            case success, pending, warning
        }

        let label: String
        /// Between 0 and 100.
        let usedPercent: Double
        let used: String
        let resetsIn: String?
        let pace: Pace?
        let tone: Tone

        var id: String { label }

        init(json: JSON) {
            label = json.string("label")
            usedPercent = json.double("used_percent")
            used = json.string("used")
            resetsIn = json.optionalString("resets_in")
            pace = json.optionalString("pace").flatMap(Pace.init)
            tone = Tone(rawValue: json.string("tone")) ?? .success
        }
    }

    let sections: [Section]
    let notes: [String]

    init(json: JSON) {
        sections = json.objects("sections").map { section in
            Section(
                agent: Agent(rawValue: section.string("agent")) ?? .claude, name: section.optionalString("name"),
                account: section.optionalString("account"),
                plan: section.optionalString("plan"), serverIDs: section.strings("server_ids"), servers: section.strings("servers"),
                windows: section.objects("windows").map(Window.init(json:)),
                note: section.optionalString("note"), gateway: section.bool("gateway"),
                resets: section.object("resets").map(LimitResets.init(json:)))
        }
        notes = json.strings("notes")
    }
}

/// The limit resets an account holds, one option for each kind, and who uses one: a server for one of
/// its accounts, or the gateway for one of its own.
struct LimitResets: Equatable {
    struct Option: Identifiable, Equatable {
        let id: String
        /// "Weekly Reset".
        let title: String
        /// "Refills the weekly limit · 2 left · Expires in 9 days".
        let detail: String
        let usable: Bool
        /// It can only be used at a limit it refills.
        let atLimit: Bool
        /// Why it can't be used now.
        let note: String?
        /// "Use a weekly reset?"
        let question: String
        /// "Refills the weekly limit now. It spends 1 of the 2 left, and can't be undone."
        let consequence: String

        init(json: JSON) {
            id = json.string("id")
            title = json.string("title")
            detail = json.string("detail")
            usable = json.bool("usable")
            atLimit = json.bool("at_limit")
            note = json.optionalString("note")
            question = json.string("question")
            consequence = json.string("consequence")
        }
    }

    enum Target: Equatable {
        case server(serverID: String, accountID: String)
        case gateway(accountID: String)

        init(json: JSON) {
            self = json.string("type") == "gateway"
                ? .gateway(accountID: json.string("account_id"))
                : .server(serverID: json.string("server_id"), accountID: json.string("account_id"))
        }

        var json: JSON {
            switch self {
            case .server(let serverID, let accountID): ["type": "server", "server_id": serverID, "account_id": accountID]
            case .gateway(let accountID): ["type": "gateway", "account_id": accountID]
            }
        }
    }

    /// "2 resets".
    let title: String
    /// "First expires in 9 days".
    let detail: String?
    let options: [Option]
    let target: Target

    init(json: JSON) {
        title = json.string("title")
        detail = json.optionalString("detail")
        options = json.objects("options").map(Option.init(json:))
        target = Target(json: json.object("target") ?? [:])
    }
}

/// What the servers found in the threads' messages for the sidebar's search, by thread.
struct MessageSearch: Equatable {
    var query = ""
    /// Some server may still answer.
    var searching = false
    var matches: [String: MessageMatch] = [:]
    /// The threads found, best first, then what servers that answered later found.
    var order: [String] = []
    /// The threads, bots and group chats whose names fit, best first.
    var chats: [PanelRanking.Row] = []
}

extension MessageSearch {
    init(json: JSON) {
        query = json.string("query")
        searching = json.bool("searching")
        let found = json.objects("matches").map { ($0.string("thread_id"), MessageMatch(json: $0)) }
        matches = Dictionary(found, uniquingKeysWith: { first, _ in first })
        var seen = Set<String>()
        order = found.map(\.0).filter { seen.insert($0).inserted }
        chats = json.objects("chats").map(PanelRanking.Row.init(json:))
    }
}

/// The message a search found a thread by, in parts that set off what was searched for.
struct MessageMatch: Equatable {
    struct Part: Equatable {
        let text: String
        let matched: Bool
    }

    /// The user wrote it, or else the agent.
    let byUser: Bool
    let parts: [Part]
    /// The message, which the thread opens at.
    let itemID: String?
    /// The link that opens the thread at the words, and when they were said or highlighted, when AI found it.
    let quote: String?
    let passage: Passage?
    let at: Double?

    /// What it is, when the user looked for it rather than for its chat.
    enum Passage: String {
        case message, quote, highlight
    }

    init(json: JSON) {
        byUser = json.string("speaker") == "user"
        parts = json.objects("parts").map { Part(text: $0.string("text"), matched: $0.bool("matched")) }
        itemID = json["item_id"] as? String
        quote = json.optionalString("quote")
        passage = json.optionalString("passage").flatMap(Passage.init(rawValue:))
        at = (json["at"] as? NSNumber)?.doubleValue
    }
}

/// A server's machine as its dropdown shows it, ready to draw.
struct ServerStats: Equatable {
    enum Shown: Equatable {
        case loading
        case shown(ServerStats)
        /// The server can't say.
        case unknown
    }

    /// What a dropdown shows before its machine answers, and once it can't: the rows with
    /// nothing in them, so that nothing moves when the stats come.
    struct Placeholders: Equatable {
        let loading: ServerStats
        let unknown: ServerStats
    }

    struct Row: Equatable, Identifiable {
        enum Kind: String {
            case cpu, memory, download, upload, disk, os
        }

        /// The system whose mark goes before the value.
        enum Mark: String {
            case macos, ubuntu, debian, fedora, centos, rhel, rocky, alma, arch, opensuse, alpine, nixos, windows, linux
        }

        let kind: Kind
        let label: String
        /// "2 cores", or the total.
        let detail: String?
        /// What is used of the total.
        let used: String?
        let value: String
        /// The newest last.
        let bars: [Bar]
        let fill: Bar?
        let mark: Mark?

        var id: String { kind.rawValue }

        init(json: JSON) {
            kind = Kind(rawValue: json.string("kind")) ?? .cpu
            label = json.string("label")
            detail = json.optionalString("detail")
            used = json.optionalString("used")
            value = json.string("value")
            bars = json.objects("bars").map(Bar.init(json:))
            fill = json.object("fill").map(Bar.init(json:))
            mark = json.optionalString("mark").flatMap(Mark.init(rawValue:))
        }
    }

    /// How tall a bar is, or how full a meter, from 0 to 1, and its colour.
    struct Bar: Equatable {
        let height: Double
        let tone: LimitsReport.Window.Tone

        init(json: JSON) {
            height = json.double("height")
            tone = LimitsReport.Window.Tone(rawValue: json.string("tone")) ?? .success
        }
    }

    /// How long the machine has been up: "2d 10h".
    let uptime: String
    let rows: [Row]

    init(json: JSON) {
        uptime = json.string("uptime")
        rows = json.objects("rows").map(Row.init(json:))
    }
}

/// What becomes of a thread's worktree once its pull request merges.
enum WorktreeCleanup: String, CaseIterable, Identifiable {
    case off
    case buildFiles = "build_files"
    case delete

    var id: String { rawValue }

    var title: String {
        switch self {
        case .off: "Off"
        case .buildFiles: "Build Files Only"
        case .delete: "Whole Worktree"
        }
    }
}
