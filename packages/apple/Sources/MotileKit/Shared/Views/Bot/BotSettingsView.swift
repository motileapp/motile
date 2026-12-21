import SwiftUI

/// A model a bot can run, under one of its server's accounts.
struct BotModelChoice: Equatable, Identifiable {
    let model: ModelInfo
    let account: AgentAccount
    let label: String
    var id: String { "\(account.id)/\(model.id)" }
}

/// What the settings change of a bot, kept until they are saved.
struct BotSettingsDraft: Equatable {
    var name: String
    var description: String
    var shape: BotShape
    var color: BotColor
    var choice: String?
    var effort: String
    var access: Access
    var muted: Bool

    /// The bot's settings, its effort the one its model runs at when it has none of its own.
    init(bot: BotInfo, choice: BotModelChoice?) {
        name = bot.name
        description = bot.description
        shape = bot.shape
        color = bot.color
        self.choice = choice?.id
        effort = Self.effort(bot.effort ?? "", of: choice?.model)
        access = bot.access
        muted = bot.muted
    }

    static func effort(_ effort: String, of model: ModelInfo?) -> String {
        guard let model, !model.effortChoices.contains(effort) else { return effort }
        return model.defaultEffort ?? model.effortChoices.first ?? ""
    }

    /// What `update_bot` is sent: only what changed since the settings opened.
    func change(from old: BotSettingsDraft, choices: [BotModelChoice]) -> JSON {
        var change: JSON = [:]
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !name.isEmpty, name != old.name { change["name"] = name }
        let description = description.trimmingCharacters(in: .whitespacesAndNewlines)
        if description != old.description { change["description"] = description }
        if shape != old.shape || color != old.color { change["face"] = ["shape": shape.rawValue, "color": color.rawValue] }
        if choice != old.choice, let picked = choices.first(where: { $0.id == choice }) {
            change["model"] = picked.model.id
            change["agent_account"] = picked.account.id
        }
        if effort != old.effort { change["effort"] = effort }
        if access != old.access { change["access"] = access.rawValue }
        if muted != old.muted { change["muted"] = muted }
        return change
    }
}

extension AppStore {
    /// The models a bot can run on its server, each with its account.
    func botModelChoices(_ bot: BotInfo) -> [BotModelChoice] {
        guard let server = server(bot.serverID) else { return [] }
        let agents = server.switchesAccounts ? Agent.allCases : [bot.agent]
        return agents.flatMap { agent in
            server.accounts(of: agent).flatMap { account in
                server.models.filter { $0.runs(under: account) }.map { model in
                    BotModelChoice(model: model, account: account, label: "\(agent.name) · \(server.label(of: model, account: account.id))")
                }
            }
        }
    }

    /// The bot's choices by account, as the composer's picker lists them.
    func botPickerChoices(_ bot: BotInfo) -> [(title: String, name: String?, account: AgentAccount, models: [ModelInfo])] {
        guard let server = server(bot.serverID) else { return [] }
        return botPickerChoices(on: server, agents: server.switchesAccounts ? Agent.allCases : [bot.agent])
    }

    /// The models of the agents' accounts on the server, by account, as the composer's picker lists them.
    func botPickerChoices(on server: Server, agents: [Agent]) -> [(title: String, name: String?, account: AgentAccount, models: [ModelInfo])] {
        var choices: [(title: String, name: String?, account: AgentAccount, models: [ModelInfo])] = []
        for agent in agents {
            let accounts = server.accounts(of: agent)
            for account in accounts {
                let models = server.models.filter { $0.runs(under: account) }
                guard !models.isEmpty else { continue }
                choices.append((agent.name, accounts.count > 1 && !account.gateway ? account.name : nil, account, models))
            }
        }
        return choices
    }

    /// What the bot runs, which isn't among `choices` when its server doesn't list its model.
    func botModelChoice(_ bot: BotInfo, among choices: [BotModelChoice]) -> BotModelChoice? {
        if let listed = choices.first(where: { $0.account.id == bot.agentAccount && $0.model.named(bot.model) }) { return listed }
        guard let server = server(bot.serverID), let account = server.account(bot.agentAccount, of: bot.agent),
              let model = server.running(bot.model, account: account.id, of: bot.agent, effort: bot.effort) else { return nil }
        return BotModelChoice(model: model, account: account, label: server.label(of: model, account: account.id))
    }
}

extension BotInfo {
    func deletion(_ store: AppStore) -> Confirmation {
        Confirmation(
            title: "Delete \(name)?", message: "Its chat, its memory, its home folder and the agents it started on its server are deleted.",
            answers: [Answer(title: "Delete", variant: .danger) { store.deleteBot(self) }],
            typed: "I want to delete \(name)"
        )
    }
}

/// A bot's settings: its face, name and description, its instructions, how its agent runs, and
/// whether it alerts. A sheet on iOS; on the Mac, a page in place of the chat.
struct BotSettingsView: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    /// How far the page's title starts from its left edge: past the window's buttons when the
    /// sidebar is hidden. Only the Mac's page has one.
    let titleInset: CGFloat
    @State private var draft: BotSettingsDraft?
    @State private var opened: BotSettingsDraft?
    @State private var instructions: Loaded<String>
    @State private var editedInstructions: String
    @State private var saving = false

    /// Opens with the instructions as last read, if they were, while it reads them again.
    init(bot: BotInfo, titleInset: CGFloat = 20) {
        self.bot = bot
        self.titleInset = titleInset
        _instructions = State(initialValue: bot.instructions.map { .ready($0) } ?? .loading)
        _editedInstructions = State(initialValue: bot.instructions ?? "")
    }

    private var choices: [BotModelChoice] { store.botModelChoices(bot) }
    private var picked: BotModelChoice? { choices.first { $0.id == draft?.choice } ?? store.botModelChoice(bot, among: choices) }
    private var efforts: [String] { picked?.model.effortChoices ?? [] }

    var body: some View {
        content
            .disabled(saving)
            .onAppear {
                guard draft == nil else { return }
                let settings = BotSettingsDraft(bot: bot, choice: store.botModelChoice(bot, among: choices))
                (draft, opened) = (settings, settings)
                store.loadBotFaces()
                store.readBotFile(bot, "instructions") { result in
                    switch result {
                    case .success(let text):
                        // What was typed meanwhile stays.
                        if editedInstructions == instructions.value ?? "" { editedInstructions = text }
                        instructions = .ready(text)
                    case .failure(let error):
                        guard instructions.value == nil else { return }
                        instructions = .failed(error.localizedDescription)
                    }
                }
            }
    }

    private var changed: Bool {
        guard let draft, let opened else { return false }
        return !draft.change(from: opened, choices: choices).isEmpty || instructionsChanged
    }

    private var instructionsChanged: Bool {
        guard let text = instructions.value else { return false }
        return editedInstructions != text
    }

    private func save() {
        guard let draft, let opened, !draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let change = draft.change(from: opened, choices: choices)
        if !change.isEmpty { store.updateBot(bot, change) }
        guard instructionsChanged else { return store.editingBotID = nil }
        saving = true
        store.writeBotFile(bot, "instructions", text: editedInstructions) { saved in
            saving = false
            guard saved else { return }
            store.editingBotID = nil
        }
    }

    private func bind<Value>(_ path: WritableKeyPath<BotSettingsDraft, Value>) -> Binding<Value> {
        Binding { (draft ?? BotSettingsDraft(bot: bot, choice: nil))[keyPath: path] } set: { draft?[keyPath: path] = $0 }
    }

    private var pickChoice: Binding<String?> {
        Binding { draft?.choice } set: { id in
            draft?.choice = id
            if let effort = draft?.effort { draft?.effort = BotSettingsDraft.effort(effort, of: choices.first { $0.id == id }?.model) }
        }
    }

    /// What the model picker chooses for: the settings being edited, kept until Save.
    private var modelTarget: ModelPickerTarget {
        let server = store.server(bot.serverID)
        let model = picked?.model
        let account = picked?.account
        return ModelPickerTarget(
            choices: store.botPickerChoices(bot), server: server, model: model, account: account,
            modelLabel: model.map { model in server?.label(of: model, account: account?.id) ?? model.shortName } ?? "No model",
            proxied: model.map { server?.runsThroughGateway(account?.id, of: $0.agent) ?? false } ?? false,
            pinned: model.map { server?.runsPinned(account?.id, of: $0.agent) ?? false } ?? false,
            effort: efforts.isEmpty ? nil : draft?.effort, contexts: false, access: draft?.access ?? bot.access,
            setModel: { model, account in pickChoice.wrappedValue = BotModelChoice(model: model, account: account, label: "").id },
            setEffort: { draft?.effort = $0 },
            setAccess: { draft?.access = $0 }
        )
    }

    private var instructionsPlaceholder: String { "Who \(bot.name) is and how it works" }

    /// Leaves the settings for the links that decide what its server controls, scrolled to and
    /// lit, so it is offered only while nothing is unsaved.
    private func editLinks() {
        store.editingBotID = nil
        store.openSettingsLit(.servers, target: "links")
    }

    #if os(macOS)
    /// How wide a row's field is, beside what the row is about.
    private static let fieldWidth: CGFloat = 300

    private var content: some View {
        RoutePage(titleInset: titleInset, back: { store.editingBotID = nil }) {
            Text("\(bot.name) Settings")
                .font(ControlSize.regular.font)
        } actions: {
            ActionButton("Save", variant: .primary, pending: saving) { save() }
                .keyboardShortcut("s", modifiers: .command)
                .disabled(!changed)
        } content: {
            ScrollView {
                VStack(alignment: .leading, spacing: SettingsGroupTitle.groupGap) {
                    VStack(spacing: 20) {
                        BotFace(drawing: store.botFaces[bind(\.shape).wrappedValue] ?? bot.drawing, color: bind(\.color).wrappedValue, side: scaled(80))
                            .animation(.snappy, value: bind(\.shape).wrappedValue)
                        BotFacePicker(shape: bind(\.shape), color: bind(\.color))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 8)
                    SettingsGroup("bot.profile", "Profile") {
                        SettingsRow {
                            SettingsLabel("Name")
                        } trailing: {
                            InputField("Name", text: bind(\.name), size: .large)
                                .frame(width: Self.fieldWidth)
                        }
                        ThemeDivider()
                        SettingsRow {
                            SettingsLabel("Description", description: "What it is for, in a line. It shows under its name.")
                        } trailing: {
                            InputField("What it is for", text: bind(\.description), size: .large)
                                .frame(width: Self.fieldWidth)
                        }
                    }
                    SettingsGroup("bot.instructions", "Instructions", caption: "AGENTS.md in its home folder, which it reads before every turn.", carded: false) {
                        instructionsField
                    }
                    SettingsGroup("bot.agent", "Agent") {
                        SettingsRow {
                            SettingsLabel("Model", description: (draft?.access ?? bot.access).detail)
                        } trailing: {
                            ModelPickerField(target: modelTarget, size: .large, variant: .outline, trailing: true)
                                .fixedSize()
                        }
                        if let server = store.server(bot.serverID) {
                            ThemeDivider()
                            SettingsRow(control: settingsTextHeight) {
                                SettingsLabel("Server")
                            } trailing: {
                                HStack(spacing: 6) {
                                    Image(server.icon.symbol, size: .sm)
                                    Text(server.shortName)
                                        .font(.ui(.sm))
                                }
                                .foregroundStyle(Color.themeMutedForeground)
                            }
                        }
                    }
                    if let access = store.server(bot.serverID)?.access {
                        ServerAccessGroup(access: access, editLinks: changed ? nil : editLinks)
                    }
                    SettingsGroup("bot.notifications", "Notifications") {
                        SettingsRow(control: Switch.height) {
                            SettingsLabel("Mute", description: "No alerts or notifications from it. It still works and shows what it says.")
                        } trailing: {
                            Switch(isOn: bind(\.muted))
                        }
                    }
                    SettingsGroup("bot.delete", "Delete") {
                        SettingsRow {
                            SettingsLabel("Delete \(bot.name)", description: "Its chat, its memory, its home folder and the agents it started on its server are deleted.")
                        } trailing: {
                            ActionButton("Delete Bot", variant: .danger, size: .large) {
                                store.editingBotID = nil
                                store.deletingBot = bot
                            }
                        }
                    }
                }
                .settingsColumn()
                .padding(.top, settingsPageTop)
                .padding(.bottom, settingsPageBottom)
            }
        }
    }

    @ViewBuilder private var instructionsField: some View {
        switch instructions {
        case .loading:
            Spinner(size: ControlSize.regular.symbol)
                .frame(maxWidth: .infinity, minHeight: 80)
        case .failed(let message):
            Text(message)
                .font(.ui(.xs))
                .foregroundStyle(Color.themeDestructive)
        case .ready:
            TextArea(instructionsPlaceholder, text: $editedInstructions, size: .large, monospaced: true, lines: 8, maxLines: 24)
        }
    }
    #else
    @State private var deleting: BotInfo?

    private var content: some View {
        NavigationStack {
            SettingsList {
                Section {
                    VStack(spacing: 20) {
                        BotFace(drawing: store.botFaces[bind(\.shape).wrappedValue] ?? bot.drawing, color: bind(\.color).wrappedValue, side: scaled(72))
                        BotFacePicker(shape: bind(\.shape), color: bind(\.color))
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                }
                Section {
                    TextField("Name", text: bind(\.name))
                } header: {
                    Text("Name")
                }
                Section {
                    TextField("What it is for", text: bind(\.description), axis: .vertical)
                } header: {
                    Text("Description")
                } footer: {
                    Text("What it is for, in a line. It shows under its name.")
                }
                Section {
                    NavigationLink {
                        instructionsEditor
                    } label: {
                        LabeledContent("Instructions") {
                            Text(instructions.value.map { $0.isEmpty ? "None" : "AGENTS.md" } ?? "")
                        }
                    }
                } footer: {
                    Text("AGENTS.md in its home folder, which it reads before every turn.")
                }
                Section {
                    ModelSettingsRows(target: modelTarget)
                    if let server = store.server(bot.serverID) {
                        LabeledContent("Server") { SymbolValue(server.shortName, symbol: server.icon.symbol) }
                    }
                } header: {
                    Text("Agent")
                }
                if let access = store.server(bot.serverID)?.access {
                    ServerAccessSection(access: access, editLinks: changed ? nil : editLinks, offersLinks: true)
                }
                Section {
                    Toggle("Mute", isOn: bind(\.muted))
                        .tint(Color.themePrimary)
                } footer: {
                    Text("No alerts or notifications from it. It still works and shows what it says.")
                }
                Section {
                    Button("Delete Bot", role: .destructive) { deleting = bot }
                        .foregroundStyle(Color.themeDestructive)
                        .frame(maxWidth: .infinity)
                }
            }
            .navigationTitle("Bot Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .cancellationAction) { SheetCloseButton() }
                ToolbarItem(placement: .confirmationAction) {
                    SheetConfirmButton(help: "Save", pending: saving) { save() }
                        .disabled(!changed)
                }
            }
        }
        .presentationDragIndicator(.visible)
        .asking($deleting) { $0.deletion(store) }
    }

    private var instructionsEditor: some View {
        Group {
            switch instructions {
            case .loading: PanelLoading()
            case .failed(let message): PanelMessage(text: message, failed: true)
            case .ready: TextArea(instructionsPlaceholder, text: $editedInstructions, monospaced: true, fills: true).padding(16)
            }
        }
        .background(Color.themeBackground.ignoresSafeArea())
        .navigationTitle("Instructions")
        .navigationBarTitleDisplayMode(.inline)
        .glassBackButton()
    }
    #endif
}
