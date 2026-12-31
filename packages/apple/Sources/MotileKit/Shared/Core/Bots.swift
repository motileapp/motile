import MotileShared
import SwiftUI
#if os(iOS)
import WidgetKit
#endif

/// The shapes a bot's face can have, in the New Bot page's order.
enum BotShape: String, CaseIterable, Identifiable {
    case circle, square, triangle, hexagon, home, pill, spool, blob, ghost, scroll, cloud, drop

    var id: String { rawValue }
    var title: String { rawValue.capitalized }
}

/// The colours a bot's face can have, in the New Bot page's order.
enum BotColor: String, CaseIterable, Identifiable {
    case red, orange, amber, green, teal, blue, purple, pink, brown, gray

    var id: String { rawValue }
    var title: String { rawValue.capitalized }
    var token: String { "bot-\(rawValue)" }
    var color: Color { Theme.named(token).map(Color.init(platform:)) ?? Color.themeForeground }
}

extension FaceDrawing {
    /// The outline and the eyes in a square `side` points wide.
    func path(side: CGFloat) -> Path {
        var path = outline(side: side)
        path.addPath(eyesPath(side: side))
        return path
    }

    func outline(side: CGFloat) -> Path {
        Path(outlinePath(side: side))
    }

    func eyesPath(side: CGFloat) -> Path {
        Path(eyesCGPath(side: side))
    }

    /// Strokes the face in its colour in the square `place` of the current context, whose y grows
    /// downwards.
    func draw(in place: CGRect, color: BotColor) {
        guard let context = Platform.drawing else { return }
        context.saveGState()
        context.translateBy(x: place.minX, y: place.minY)
        context.addPath(path(side: place.width).cgPath)
        context.setLineWidth(CGFloat(stroke) * place.width / CGFloat(size))
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.setStrokeColor((Theme.named(color.token) ?? Theme.foreground).drawn.cgColor)
        context.strokePath()
        context.restoreGState()
    }
}

/// What a bot does by itself: on a schedule, or when what a check returns changes. Its texts are
/// the core's.
struct RoutineInfo: Equatable, Identifiable {
    let id: String
    let name: String
    let prompt: String
    /// "daily", "weekly", "every", "watch", or "unknown" for a newer server's.
    let kind: String
    let enabled: Bool
    let builtIn: Bool
    let running: Bool
    let paused: Bool
    /// "Every day at 2:00", "When git log changes · Every 15 minutes".
    let triggerText: String
    /// "Last: Monday · 1m 40s", "Checked 2m ago", "Check failed 2m ago", "Never run", "Off".
    let statusText: String
    /// "Next: Tomorrow at 9:00"; nil while it is off or runs.
    let nextText: String?
    let nextAt: Double?
    /// When it runs as its form shows it, its times on the device's clock.
    let schedule: Schedule

    struct Schedule: Equatable {
        /// "09:00".
        let at: String
        /// "mon" … "sun".
        let days: [String]
        let minutes: Int
        /// A watch's command or address.
        let check: String
    }

    init(json: JSON) {
        id = json.string("id")
        name = json.string("name")
        prompt = json.string("prompt")
        kind = (json.object("trigger") ?? [:]).string("kind")
        let shown = json.object("shown_trigger") ?? [:]
        let check = shown.object("check") ?? [:]
        schedule = Schedule(
            at: shown.string("at"), days: shown.strings("days"),
            minutes: shown["minutes"] == nil ? shown.int("every_minutes") : shown.int("minutes"),
            check: check.optionalString("command") ?? check.string("url")
        )
        enabled = json.bool("enabled")
        builtIn = json.bool("built_in")
        running = json.bool("running")
        paused = json.bool("paused")
        triggerText = json.string("trigger_text")
        statusText = json.string("status_text")
        nextText = json.optionalString("next_text")
        nextAt = json.optionalDouble("next_run_at")
    }

    var symbol: Symbol {
        switch kind {
        case "watch": .eye
        case "every": .repeat
        default: .clock
        }
    }
}

/// A bot as its server and the core describe it.
struct BotInfo: Equatable, Identifiable {
    /// The project its server knows its home folder by, as the protocol's `bot_project_id`.
    static func projectID(_ botID: String) -> String { "bot:\(botID)" }

    enum Section: String {
        case active, working, asleep
    }

    let id: String
    /// The thread its chat is kept in, which every request about the chat names.
    let chatID: String
    let serverID: String
    let name: String
    /// What it is for, in a line. Empty until it, or the user, says.
    let description: String
    let shape: BotShape
    let color: BotColor
    let drawing: FaceDrawing
    let timeZone: String
    /// Its home folder on its server.
    let home: String
    let agent: Agent
    let agentAccount: String
    let model: String?
    let effort: String?
    let access: Access
    let createdAt: Double
    private(set) var asleepAt: Double?
    let muted: Bool
    private(set) var position: Double
    let workingPosition: Double
    let running: Bool
    private(set) var section: Section
    /// It waits for the user: an approval, a question or a dialog.
    let needsYou: Bool
    let unread: Bool
    /// Its card's second line: its latest message, or what it is for before it has said anything.
    let preview: String
    /// When it last said something.
    let lastAt: Double?
    let deleting: Bool
    let outOfReach: Bool
    let routines: [RoutineInfo]
    /// Its pages, the latest changed first.
    let pages: [PageInfo]
    /// The routine that runs now, by its name.
    let working: String?
    /// Its computer use has a display of its own, as on a Linux server.
    let ownScreen: Bool
    /// "Atlas is using the screen": the bot that holds its server's one screen, while one does.
    let screenText: String?
    /// Its `AGENTS.md` as this device last read it, which its settings open with at once.
    let instructions: String?
    /// When one of its memory's files last changed, for its Memory tab to read them again.
    let memoryChangedAt: Double
    /// Its chat as a thread, which the transcript, the composer and the panel open as they open one.
    private(set) var chat: ThreadInfo

    init(json: JSON) {
        id = json.string("id")
        chatID = json.string("chat_id")
        serverID = json.string("server_id")
        name = json.string("name")
        description = json.string("description")
        let face = json.object("face") ?? [:]
        shape = BotShape(rawValue: face.string("shape")) ?? .circle
        color = BotColor(rawValue: face.string("color")) ?? .blue
        drawing = FaceDrawing(json: json.object("drawing") ?? [:])
        timeZone = json.string("time_zone")
        home = json.string("home")
        agent = Agent(rawValue: json.string("agent")) ?? .claude
        agentAccount = json.optionalString("agent_account").flatMap { $0.isEmpty ? nil : $0 } ?? agent.rawValue
        model = json.optionalString("model")
        effort = json.optionalString("effort")
        access = Access(rawValue: json.string("access")) ?? .auto
        createdAt = json.double("created_at")
        asleepAt = json.optionalDouble("asleep_at")
        muted = json.bool("muted")
        let position = json.double("position")
        self.position = position > 0 ? position : createdAt
        let workingPosition = json.double("working_position")
        self.workingPosition = workingPosition > 0 ? workingPosition : createdAt
        running = json.bool("running")
        section = Section(rawValue: json.string("section")) ?? .active
        needsYou = json.bool("needs_you")
        unread = json.bool("unread")
        preview = json.string("preview")
        lastAt = json.optionalDouble("last_at")
        deleting = json.bool("deleting")
        outOfReach = json.bool("out_of_reach")
        routines = json.objects("routines").map(RoutineInfo.init(json:))
        pages = json.objects("pages").map(PageInfo.init(json:))
        working = json.optionalString("working")
        ownScreen = json.bool("own_screen")
        screenText = json.optionalString("screen_text")
        instructions = json.optionalString("instructions")
        memoryChangedAt = json.double("memory_changed_at")
        var chat = json
        chat["id"] = chatID
        chat["title"] = name
        chat["project_id"] = ""
        chat["cwd"] = home
        chat["needs_approval"] = json.bool("needs_approval") || json.optionalString("asking") != nil
        chat["section"] = Self.threadSection(section).rawValue
        self.chat = ThreadInfo(json: chat)
    }

    static func threadSection(_ section: Section) -> ThreadSection {
        switch section {
        case .active: .active
        case .working: .working
        case .asleep: .sleeping
        }
    }

    var isAsleep: Bool { asleepAt != nil }

    #if os(iOS)
    var widgetState: WidgetBot.State {
        if isAsleep { return .resting }
        if needsYou { return .needsYou }
        return chat.busy ? .working : .idle
    }
    #endif

    /// The bot put to rest at `at`, or woken with nil, as its server will say it is: here at once,
    /// before its server answers.
    func resting(at: Double?, keepPlace: Bool = false) -> BotInfo {
        var bot = self
        bot.asleepAt = at
        bot.section = at != nil ? .asleep : chat.busy && !needsYou && !outOfReach ? .working : .active
        if at == nil, !keepPlace {
            bot.position = max(position, Date().timeIntervalSince1970)
            bot.chat.position = bot.position
        }
        bot.chat.section = Self.threadSection(bot.section)
        return bot
    }

    func with(chat: ThreadInfo) -> BotInfo {
        var bot = self
        bot.chat = chat
        return bot
    }

    /// The bot among the active threads, as a working one is while working threads have no shelf.
    var unshelved: BotInfo {
        guard section == .working else { return self }
        var bot = self
        bot.section = .active
        bot.chat.section = .active
        return bot
    }

    /// What it is waiting for the user to answer, as its chat waits for it.
    var waitsFor: Ask? { chat.waitsFor }

    /// Where the sidebar lists it, among the threads of its part: by position while awake, by
    /// when it fell asleep in the Resting section.
    var listedAt: Double {
        switch section {
        case .active: position
        case .working: workingPosition
        case .asleep: asleepAt ?? 0
        }
    }

    /// The line under its name in its header: what it is for, and its server.
    func subtitle(server: String?) -> String {
        [description, server ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// The bot the New Bot page or sheet makes.
struct NewBot: Equatable {
    var name = ""
    var shape = BotShape.allCases.randomElement() ?? .circle
    var color = BotColor.allCases.randomElement() ?? .blue
    /// The server it is made on, where there is a choice.
    var serverID: String?
    /// The model it runs, under which account and at which effort, once picked on the page. Until
    /// then the composer's last choices on its server.
    var model: String?
    var agentAccount: String?
    var effort: String?
    /// How much it may do without asking.
    var access = Access.auto
    /// Its server is making it.
    var creating = false

    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
}

extension AppStore {
    func bot(ofChat id: String?) -> BotInfo? {
        id.flatMap { botIDsByChat[$0] }.flatMap { bots[$0] }
    }

    func bot(_ id: String?) -> BotInfo? {
        id.flatMap { bots[$0] }
    }

    /// The awake bots' and group chats' chats, on the Bots shelf above the threads.
    var listedBots: [ThreadInfo] { Self.merged([], activeBots.map(\.chat) + activeGroups.map(\.chat)) }
    /// The active threads, on the Threads shelf under the bots.
    var listedActive: [ThreadInfo] { activeThreads }
    /// Whether the bots and the threads at the top each sit under a line: only while both are there.
    var showsTopShelves: Bool { Self.showsTopShelves(bots: listedBots, active: listedActive, drafts: listedDrafts) }

    static func showsTopShelves(bots: [ThreadInfo], active: [ThreadInfo], drafts: [ListedDraft]) -> Bool {
        !bots.isEmpty && (!active.isEmpty || !drafts.isEmpty)
    }

    /// The bots and the active threads in the sidebar's order, those of the shelves that are open.
    var listedTop: [ThreadInfo] {
        guard showsTopShelves else { return listedBots + listedActive }
        return (shelfExpanded(Self.botsExpandedKey) ? listedBots : []) + (shelfExpanded(Self.threadsExpandedKey) ? listedActive : [])
    }
    /// The working threads and the working bots' chats, as the working shelf lists them.
    var listedWorking: [ThreadInfo] { Self.merged(workingThreads, workingBots.map(\.chat) + workingGroups.map(\.chat)) }

    private static func merged(_ threads: [ThreadInfo], _ chats: [ThreadInfo]) -> [ThreadInfo] {
        guard !chats.isEmpty else { return threads }
        return (threads + chats).sorted(by: ThreadInfo.listed)
    }

    func apply(bots new: [BotInfo], serverID: String) {
        var kept = bots.filter { $0.value.serverID != serverID }
        for bot in new { kept[bot.id] = bot }
        for (id, server) in botDeletions where server == serverID && !new.contains(where: { $0.id == id }) {
            botDeletions[id] = nil
            deletedBots[id] = nil
        }
        setBots(kept)
        if case .thread(let id) = selection, anyThread(id) == nil { openEmptyDraft() }
        markOpenThreadSeen()
        restoreSelection()
    }

    func upsert(_ bot: BotInfo) {
        guard bots[bot.id] != bot else { return }
        setBot(bot)
        markOpenThreadSeen()
    }

    func setBot(_ bot: BotInfo) {
        var all = bots
        all[bot.id] = bot
        setBots(all)
    }

    func removeBot(_ id: String) {
        botDeletions[id] = nil
        deletedBots[id] = nil
        hideBot(id)
    }

    /// Takes the bot out of every list and out of view.
    func hideBot(_ id: String) {
        guard let bot = bots[id] else { return }
        var all = bots
        all[id] = nil
        setBots(all)
        rightPanel.forget(bot.chatID)
        if editingBotID == id { editingBotID = nil }
        if openPage?.botID == id { closePage() }
        leftPages[id] = nil
        if selection == .thread(bot.chatID) { openEmptyDraft() }
    }

    /// Puts every bot where the sidebar lists it, and changes only the lists that changed.
    func setBots(_ new: [String: BotInfo]) {
        var new = new
        for id in botDeletions.keys {
            guard let deleted = new.removeValue(forKey: id) else { continue }
            deletedBots[id] = deleted
        }
        bots = new
        leftPages = leftPages.filter { new[$0.key] != nil }
        botIDsByChat = Dictionary(new.values.map { ($0.chatID, $0.id) }, uniquingKeysWith: { first, _ in first })
        let listed = new.values.map { workingShelf ? $0 : $0.unshelved }.sorted { ($0.listedAt, $0.id) > ($1.listedAt, $1.id) }
        let active = listed.filter { $0.section == .active }
        let working = listed.filter { $0.section == .working }
        let sleeping = listed.filter { $0.section == .asleep }
        if active != activeBots { activeBots = active }
        if working != workingBots { workingBots = working }
        if sleeping != sleepingBots { sleepingBots = sleeping }
        showSelectedThread()
    }

    #if os(iOS)
    /// Every bot as the Bot widget offers it, by name. None while signed out.
    var widgetBots: [WidgetBot] {
        guard account.signedIn else { return [] }
        return bots.values
            .map { bot in
                WidgetBot(
                    serverId: bot.serverID, serverName: server(bot.serverID)?.shortName ?? "", botId: bot.id, chatId: bot.chatID,
                    name: bot.name, shape: bot.shape.rawValue, color: bot.color.rawValue, preview: bot.preview, lastAt: bot.lastAt,
                    state: bot.widgetState, routine: bot.working)
            }
            .sorted { ($0.name.localizedLowercase, $0.id) < ($1.name.localizedLowercase, $1.id) }
    }
    #endif

    /// The faces the New Bot page offers, asked of the core once. A phone keeps them for its
    /// notification extension, which draws bots' pictures without the core.
    func loadBotFaces() {
        guard botFaces.isEmpty else { return }
        core.send("bot_faces") { [weak self] result in
            guard case .success(let answer) = result else { return }
            #if os(iOS)
            if SharedState.setBotFaces(answer.objects("faces")) { WidgetCenter.shared.reloadTimelines(ofKind: WidgetKind.bot) }
            #endif
            let faces = answer.objects("faces").compactMap { face in
                BotShape(rawValue: face.string("shape")).map { ($0, FaceDrawing(json: face.object("drawing") ?? [:])) }
            }
            self?.botFaces = Dictionary(faces, uniquingKeysWith: { first, _ in first })
        }
    }

    /// The servers a bot can be made on: the connected ones, the composer's first.
    var botServers: [Server] {
        let current = composerServer?.id
        return servers.filter { $0.state == .connected }.sorted { ($0.id == current ? 0 : 1) < ($1.id == current ? 0 : 1) }
    }

    /// Opens the New Bot page, or the sheet on iOS.
    func openNewBot(named name: String = "") {
        closeRoute()
        closePanel()
        loadBotFaces()
        let remembered = preferences.string("newBot.server")
        newBot = rememberedNewBot(named: name, on: botServers.first { $0.id == remembered }?.id ?? botServers.first?.id)
    }

    /// A new bot with the access the last one was made with, on `serverID`, whose last model it runs.
    func rememberedNewBot(named name: String, on serverID: String?) -> NewBot {
        var bot = NewBot()
        bot.name = name
        bot.serverID = serverID
        bot.access = Access(rawValue: preferences.string("newBot.access") ?? "") ?? .auto
        return bot
    }

    /// Makes the new bot on another server, with that server's models.
    func setNewBotServer(_ id: String) {
        guard newBot?.serverID != id else { return }
        newBot?.serverID = id
        newBot?.model = nil
        newBot?.agentAccount = nil
        newBot?.effort = nil
    }

    /// The model a new bot runs, its account and its effort: those picked for it, else the last
    /// bot's on its server, else the composer's last there, else the server's first.
    func newBotRuns(_ bot: NewBot, on server: Server) -> (model: ModelInfo?, account: AgentAccount?, effort: String?) {
        func last(_ name: String) -> String? {
            preferences.string("newBot.\(name)-\(server.id)") ?? preferences.string("new.\(name)-\(server.id)")
        }
        let accountID = bot.agentAccount ?? last("agentAccount")
        guard let model = Server.model(bot.model ?? last("model"), account: accountID, among: server.models) else { return (nil, nil, nil) }
        let remembered = server.account(accountID, of: model.agent)
        let account = remembered.flatMap { model.runs(under: $0) ? $0 : nil } ?? server.accounts(of: model.agent).first { model.runs(under: $0) }
        let effort = model.efforts.isEmpty ? nil : BotSettingsDraft.effort(bot.effort ?? last("effort") ?? "", of: model)
        return (model, account, effort)
    }

    /// Keeps what the bot was made with for the next one: its server, its access, and its model,
    /// account and effort on that server.
    private func rememberNewBot(_ bot: NewBot, on server: Server, runs: (model: ModelInfo?, account: AgentAccount?, effort: String?)) {
        preferences.set("newBot.server", server.id)
        preferences.set("newBot.access", bot.access.rawValue)
        preferences.set("newBot.model-\(server.id)", runs.model?.id)
        preferences.set("newBot.agentAccount-\(server.id)", runs.account?.id)
        preferences.set("newBot.effort-\(server.id)", runs.effort)
    }

    /// What the New Bot page's model picker chooses for: the bot it makes.
    func newBotPickerTarget(_ bot: NewBot) -> ModelPickerTarget? {
        guard let server = server(bot.serverID ?? botServers.first?.id) else { return nil }
        let runs = newBotRuns(bot, on: server)
        return ModelPickerTarget(
            choices: botPickerChoices(on: server, agents: Agent.allCases), server: server, model: runs.model, account: runs.account,
            modelLabel: runs.model.map { server.label(of: $0, account: runs.account?.id) } ?? "No model",
            proxied: runs.model.map { server.runsThroughGateway(runs.account?.id, of: $0.agent) } ?? false,
            pinned: runs.model.map { server.runsPinned(runs.account?.id, of: $0.agent) } ?? false,
            effort: runs.effort, contexts: false, access: bot.access,
            setModel: { [unowned self] model, account in
                newBot?.model = model.id
                newBot?.agentAccount = account.id
            },
            setEffort: { [unowned self] in newBot?.effort = $0 },
            setAccess: { [unowned self] in newBot?.access = $0 }
        )
    }

    /// Makes the bot on its server with the model picked for it, and opens it once its server has
    /// it. Its greeting comes from the server. Without `new`, the New Bot page's.
    func createBot(_ new: NewBot? = nil) {
        let fromPage = new == nil
        guard var bot = new ?? newBot, !bot.creating, !bot.trimmedName.isEmpty, let server = server(bot.serverID ?? botServers.first?.id) else { return }
        bot.creating = true
        if fromPage { newBot = bot }
        let runs = newBotRuns(bot, on: server)
        var request: JSON = [
            "id": UUID().uuidString.lowercased(), "name": bot.trimmedName, "face": ["shape": bot.shape.rawValue, "color": bot.color.rawValue],
            "agent": (runs.model?.agent ?? .claude).rawValue, "access": bot.access.rawValue, "time_zone": TimeZone.current.identifier,
        ]
        request["model"] = runs.model?.id
        request["agent_account"] = runs.account?.id
        request["effort"] = runs.effort
        core.send("request", ["server_id": server.id, "request": ["type": "create_bot", "bot": request]]) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let answer):
                let made = BotInfo(json: (answer.object("bot") ?? [:]).merging(["server_id": server.id]) { kept, _ in kept })
                if self.bots[made.id] == nil { self.setBot(made) }
                self.rememberNewBot(bot, on: server, runs: runs)
                if fromPage { self.newBot = nil }
                self.show(.thread(made.chatID))
                self.focusComposer()
            case .failure(let error):
                if fromPage { self.newBot?.creating = false }
                self.alert(error)
            }
        }
    }

    /// Changes the bot's settings on its server, and here at once.
    func updateBot(_ bot: BotInfo, _ change: JSON) {
        request(bot.serverID, ["type": "update_bot", "bot_id": bot.id, "change": change])
    }

    func sleep(_ bot: BotInfo, fromSidebar: Bool = false) {
        guard !bot.isAsleep else { return }
        if fromSidebar { leave([bot.chat]) }
        setBot((bots[bot.id] ?? bot).resting(at: Date().timeIntervalSince1970))
        request(bot.serverID, ["type": "sleep_bot", "bot_id": bot.id])
        showUndo(UndoNotice(kind: .rest, threadIDs: [bot.chatID], text: "Rested"))
    }

    /// Wakes the bot to the top of the list, or where it was before it rested with `keepPlace`.
    func wake(_ bot: BotInfo, keepPlace: Bool = false) {
        guard bot.isAsleep else { return }
        endUndo()
        setBot((bots[bot.id] ?? bot).resting(at: nil, keepPlace: keepPlace))
        request(bot.serverID, ["type": "wake_bot", "bot_id": bot.id, "keep_place": keepPlace])
    }

    func setMuted(_ bot: BotInfo, _ muted: Bool) {
        updateBot(bot, ["muted": muted])
    }

    /// Opens the routine form on the routine, or on a new one.
    func openRoutineForm(_ routine: RoutineInfo? = nil, of bot: BotInfo) {
        editingRoutineID = routine?.id
        routineBotID = bot.id
    }

    func closeRoutineForm() {
        routineBotID = nil
        editingRoutineID = nil
    }

    func setRoutine(_ routine: RoutineInfo, of bot: BotInfo, enabled: Bool) {
        request(bot.serverID, ["type": "enable_routine", "bot_id": bot.id, "routine_id": routine.id, "enabled": enabled])
    }

    func runRoutine(_ routine: RoutineInfo, of bot: BotInfo) {
        request(bot.serverID, ["type": "run_routine", "bot_id": bot.id, "routine_id": routine.id])
    }

    func deleteRoutine(_ routine: RoutineInfo, of bot: BotInfo) {
        request(bot.serverID, ["type": "delete_routine", "bot_id": bot.id, "routine_id": routine.id])
    }

    /// Changes the routine with `change`, what of it differs. `done` says whether its server took it.
    func updateRoutine(_ routine: RoutineInfo, of bot: BotInfo, change: JSON, done: @escaping (Bool) -> Void) {
        let request: JSON = ["type": "update_routine", "bot_id": bot.id, "routine_id": routine.id, "change": change]
        self.request(bot.serverID, request, done: { done(true) }, failed: { done(false) })
    }

    /// Makes a routine for the bot. `done` says whether its server took it.
    func createRoutine(_ routine: JSON, for bot: BotInfo, done: @escaping (Bool) -> Void) {
        var routine = routine
        routine["id"] = UUID().uuidString.lowercased()
        request(bot.serverID, ["type": "create_routine", "bot_id": bot.id, "routine": routine], done: { done(true) }, failed: { done(false) })
    }

    /// Reads the bot's `AGENTS.md` (`instructions`) or `MEMORY.md` (`memory`).
    func readBotFile(_ bot: BotInfo, _ file: String, done: @escaping (Result<String, CoreBridge.CoreError>) -> Void) {
        let request: JSON = ["type": "read_bot_file", "bot_id": bot.id, "file": file]
        core.send("request", ["server_id": bot.serverID, "request": request]) { result in
            done(result.map { $0.string("text") })
        }
    }

    func writeBotFile(_ bot: BotInfo, _ file: String, text: String, done: @escaping (Bool) -> Void) {
        let request: JSON = ["type": "write_bot_file", "bot_id": bot.id, "file": file, "text": text]
        core.send("request", ["server_id": bot.serverID, "request": request]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
            done((try? result.get()) != nil)
        }
    }

    /// The bot's memory files: `MEMORY.md`, its topics by name, then the journal's months, the latest first.
    func memoryFiles(_ bot: BotInfo, done: @escaping (Result<[MemoryFile], CoreBridge.CoreError>) -> Void) {
        let request: JSON = ["type": "bot_memory_files", "bot_id": bot.id]
        core.send("request", ["server_id": bot.serverID, "request": request]) { result in
            done(result.map { $0.objects("files").map(MemoryFile.init) })
        }
    }

    /// The file's text: of a journal's month only its latest `entries`, with how many `earlier` ones it leaves out.
    func readMemory(_ bot: BotInfo, _ path: String, entries: Int? = nil, done: @escaping (Result<(text: String, earlier: Int), CoreBridge.CoreError>) -> Void) {
        var request: JSON = ["type": "read_bot_memory", "bot_id": bot.id, "path": path]
        request["entries"] = entries
        core.send("request", ["server_id": bot.serverID, "request": request]) { result in
            done(result.map { ($0.string("text"), $0.int("earlier")) })
        }
    }

    /// Writes the file, refused when it no longer has `base`, the text the user changed.
    func writeMemory(_ bot: BotInfo, _ path: String, text: String, base: String?, done: @escaping (Bool) -> Void) {
        var request: JSON = ["type": "write_bot_memory", "bot_id": bot.id, "path": path, "text": text]
        request["base"] = base
        core.send("request", ["server_id": bot.serverID, "request": request]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
            done((try? result.get()) != nil)
        }
    }

    /// The versions of the bot's memory its server keeps, the latest first.
    func memoryHistory(_ bot: BotInfo, done: @escaping (Result<[MemoryVersion], CoreBridge.CoreError>) -> Void) {
        let request: JSON = ["type": "bot_memory_history", "bot_id": bot.id]
        core.send("request", ["server_id": bot.serverID, "request": request]) { result in
            done(result.map { $0.objects("versions").map(MemoryVersion.init) })
        }
    }

    func readMemoryVersion(_ bot: BotInfo, _ version: MemoryVersion, done: @escaping (Result<String, CoreBridge.CoreError>) -> Void) {
        let request: JSON = ["type": "read_memory_version", "bot_id": bot.id, "version_id": version.id]
        core.send("request", ["server_id": bot.serverID, "request": request]) { result in
            done(result.map { $0.string("text") })
        }
    }

    /// Writes the version back to its file. `done` says whether it was.
    func restoreMemoryVersion(_ bot: BotInfo, _ version: MemoryVersion, done: @escaping (Bool) -> Void) {
        let request: JSON = ["type": "restore_memory_version", "bot_id": bot.id, "version_id": version.id]
        core.send("request", ["server_id": bot.serverID, "request": request]) { [weak self] result in
            if case .failure(let error) = result { self?.alert(error) }
            done((try? result.get()) != nil)
        }
    }

    func openBotSettings(_ bot: BotInfo) {
        closePanel()
        closeRoute()
        editingBotID = bot.id
    }

    /// What a bot's menu offers, in groups a line divides.
    func botActions(for bot: BotInfo) -> [[RowAction]] {
        guard !bot.deleting else { return [] }
        let sleep = bot.isAsleep ? RowAction(title: "Wake") { self.wake(bot) } : RowAction(title: "Rest") { self.sleep(bot, fromSidebar: true) }
        let mute = RowAction(title: bot.muted ? "Unmute" : "Mute") { self.setMuted(bot, !bot.muted) }
        let settings = RowAction(title: "Settings") { self.openBotSettings(bot) }
        #if os(iOS)
        let first = [sleep, mute, settings, RowAction(title: "Details") { self.chipBotID = bot.id }]
        #else
        let first = [sleep, mute, settings]
        #endif
        let delete = [RowAction(title: "Delete", destructive: true) { self.deletingBot = bot }]
        guard groupableBots(on: bot.serverID).count >= 2 else { return [first, delete] }
        let group = RowAction(title: "New Group Chat") { self.openNewGroup(with: bot) }
        return [first, [group], delete]
    }
}

/// A bot's face: its outline and eyes stroked in its colour, the stroke growing with the face.
struct BotFace: View {
    let drawing: FaceDrawing
    let color: BotColor
    let side: CGFloat

    init(drawing: FaceDrawing, color: BotColor, side: CGFloat, mood: FaceMood = .still) {
        self.drawing = drawing
        self.color = color
        self.side = side
        self.mood = mood
    }

    init(drawing: FaceDrawing, color: BotColor, size: IconSize, backdrop: Color? = nil) {
        self.init(drawing: drawing, color: color, side: PlatformImage.symbolSide(size))
        self.backdrop = backdrop
    }

    /// A `moving` face shows how the bot is with its eyes.
    init(bot: BotInfo, size: IconSize, moving: Bool = false) {
        self.init(drawing: bot.drawing, color: bot.color, size: size)
        mood = moving ? bot.mood : .still
    }

    var mood = FaceMood.still
    /// The colour of what the face lies on, if it hides what is behind it: its outline filled, with
    /// a line's width of room around it.
    var backdrop: Color?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let line = CGFloat(drawing.stroke) * side / CGFloat(drawing.size)
        let style = StrokeStyle(lineWidth: line, lineCap: .round, lineJoin: .round)
        ZStack {
            if let backdrop {
                drawing.outline(side: side).fill(backdrop)
                drawing.outline(side: side).stroke(backdrop, style: StrokeStyle(lineWidth: 3 * line, lineJoin: .round))
            }
            drawing.outline(side: side).stroke(color.color, style: style)
            drawing.eyesPath(side: side).stroke(color.color, style: style)
                .modifier(EyeMotion(mood: reduceMotion ? .still : mood, unit: side / CGFloat(drawing.size), middle: drawing.eyesMiddle))
        }
        .frame(width: side, height: side)
        .accessibilityHidden(true)
    }
}

/// How a bot is, as its eyes show it: glancing from side to side while it works, looking up while
/// it waits for the user, blinking now and then while it rests, and more often while it is `eager`,
/// as a bot about to be made.
enum FaceMood {
    case still, idle, eager, working, needsYou
}

extension BotInfo {
    var mood: FaceMood {
        guard !isAsleep else { return .still }
        if needsYou { return .needsYou }
        return chat.busy ? .working : .idle
    }
}

/// Moves the eyes only by transforms, and only while they move: a repeating keyframe animation
/// would update the face on every frame, through every hold.
private struct EyeMotion: ViewModifier {
    let mood: FaceMood
    /// A point of the face's drawing, in points.
    let unit: CGFloat
    let middle: Double
    /// The mood the eyes move for and where they are in its moves.
    @State private var pose: (mood: FaceMood, value: Double)?

    func body(content: Content) -> some View {
        let value = pose.flatMap { $0.mood == mood ? $0.value : nil } ?? mood.rest
        return Group {
            switch mood {
            case .still:
                content
            case .idle, .eager:
                content.scaleEffect(x: 1, y: value, anchor: UnitPoint(x: 0.5, y: middle))
            case .working:
                content.offset(x: value * unit * 1.5)
            case .needsYou:
                content.offset(x: value * unit * 0.8, y: -value * unit * 1.6)
            }
        }
        .task(id: mood) { await move() }
    }

    private func move() async {
        let moves = mood.moves
        pose = (mood, mood.rest)
        guard !moves.isEmpty else { return }
        while !Task.isCancelled {
            for (to, duration, eased) in moves {
                if to != pose?.value {
                    withAnimation(eased ? .easeInOut(duration: duration) : .linear(duration: duration)) { pose = (mood, to) }
                }
                try? await Task.sleep(for: .seconds(duration))
                guard !Task.isCancelled else { return }
            }
        }
    }
}

private extension FaceMood {
    var rest: Double { self == .idle || self == .eager ? 1 : 0 }

    /// Its eyes' moves, each to a value over a time, eased or not, round and round.
    var moves: [(Double, Double, Bool)] {
        switch self {
        case .still: []
        case .idle: [(1, 5.5, false), (0.1, 0.08, false), (1, 0.12, false)]
        case .eager: [(1, 3.8, false), (0.1, 0.08, false), (1, 0.12, false)]
        case .working: [(-1, 0.35, true), (-1, 0.8, false), (1, 0.5, true), (1, 0.8, false), (0, 0.35, true), (0, 0.6, false)]
        case .needsYou: [(1, 0.3, true), (1, 1.6, false), (0, 0.3, true), (0, 1.0, false)]
        }
    }
}

/// One of a bot's memory files, as the Memory tab lists it.
struct MemoryFile: Identifiable, Equatable {
    enum Kind: String {
        case index, topic, journal
    }

    var id: String { path }
    let path: String
    let kind: Kind
    let bytes: Int
    let lines: Int
    let preview: String
    let changedAt: Double
    let by: String?

    init(_ json: JSON) {
        path = json.string("path")
        kind = Kind(rawValue: json.string("kind")) ?? .topic
        bytes = json.int("bytes")
        lines = json.int("lines")
        preview = json.string("preview")
        changedAt = json.double("changed_at")
        by = json.optionalString("by")
    }

    /// The file a link names, before the list has it.
    init(path: String) {
        self.path = path
        kind = path == "MEMORY.md" ? .index : path.hasPrefix("memory/journal/") ? .journal : .topic
        bytes = 0
        lines = 0
        preview = ""
        changedAt = 0
        by = nil
    }

    /// The path a memory link opens: `motile-memory:memory/deploys.md`.
    static func path(of url: URL) -> String? {
        let link = url.absoluteString
        guard link.hasPrefix(linkScheme) else { return nil }
        let path = String(link.dropFirst(linkScheme.count))
        return path.removingPercentEncoding ?? path
    }

    static let linkScheme = "motile-memory:"

    /// How many entries of a journal's month are read at a time.
    static let journalPage = 100

    /// "Show 100 earlier entries", or as many as are left.
    static func showEarlier(_ earlier: Int) -> String {
        let count = min(earlier, journalPage)
        return count == 1 ? "Show 1 earlier entry" : "Show \(count) earlier entries"
    }

    /// `MEMORY.md`, a topic's file name, or a journal's month: "December 2026".
    var name: String {
        let file = CoreBridge.pathName(path)
        guard kind == .journal else { return file }
        let parts = file.replacingOccurrences(of: ".md", with: "").split(separator: "-").compactMap { Int($0) }
        guard parts.count == 2, (1...12).contains(parts[1]) else { return file }
        return "\(DateFormatter().standaloneMonthSymbols[parts[1] - 1]) \(parts[0])"
    }

    /// "14 lines · 2h ago · You", or a journal's "3 entries · 2h ago".
    var detail: String {
        guard bytes > 0 else { return "Empty" }
        let count = kind == .journal
            ? (lines == 1 ? "1 entry" : "\(lines) entries")
            : (lines == 1 ? "1 line" : "\(lines) lines")
        return ([count, ActionsTime.ago(changedAt).capitalizedFirst] + [by].compactMap { $0 }).joined(separator: " · ")
    }
}

/// A version of one of a bot's memory files, `MEMORY.md` or `memory/<topic>.md`, that its server
/// keeps.
struct MemoryVersion: Identifiable, Equatable {
    let id: Int
    let path: String
    /// Who changed it: "You", "Ada, in its chat"…
    let by: String
    let savedAt: Double
    let deleted: Bool
    let added: Int
    let removed: Int

    init(_ json: JSON) {
        id = json.int("id")
        path = json.string("path")
        by = json.string("by")
        savedAt = json.double("saved_at")
        deleted = json.bool("deleted")
        added = json.int("added")
        removed = json.int("removed")
    }

    /// "5m ago · memory/trips.md", as its row says it under who changed it, the file left out in
    /// that file's own history; the lines it changed are beside who did.
    func detail(showsPath: Bool) -> String {
        var parts = [ActionsTime.ago(savedAt).capitalizedFirst]
        if showsPath, path != "MEMORY.md" { parts.append(path) }
        if deleted { parts.append("Deleted") }
        return parts.joined(separator: " · ")
    }
}
