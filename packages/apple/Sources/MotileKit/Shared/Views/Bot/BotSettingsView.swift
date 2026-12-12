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

    func botModelChoice(_ bot: BotInfo, among choices: [BotModelChoice]) -> BotModelChoice? {
        choices.first { $0.account.id == bot.agentAccount && $0.model.named(bot.model) }
            ?? choices.first { $0.account.id == bot.agentAccount }
            ?? choices.first
    }
}

extension BotInfo {
    func deletion(_ store: AppStore) -> Confirmation {
        Confirmation(
            title: "Delete \(name)?", message: "Its chat, its memory and its home folder are deleted. This can’t be undone.",
            answers: [Answer(title: "Delete", variant: .danger) { store.deleteBot(self) }]
        )
    }
}

/// A bot's settings: its face, name and description, its instructions, how its agent runs, and
/// whether it alerts. A sheet on iOS, a modal on the Mac.
struct BotSettingsView: View {
    @Environment(AppStore.self) private var store
    let bot: BotInfo
    @State private var draft: BotSettingsDraft?
    @State private var opened: BotSettingsDraft?
    @State private var instructions: Loaded<String> = .loading
    @State private var editedInstructions = ""
    @State private var saving = false

    private var choices: [BotModelChoice] { store.botModelChoices(bot) }
    private var picked: BotModelChoice? { choices.first { $0.id == draft?.choice } }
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
                        instructions = .ready(text)
                        editedInstructions = text
                    case .failure(let error):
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

    private var instructionsPlaceholder: String { "Who \(bot.name) is and how it works" }

    #if os(macOS)
    private static let width: CGFloat = 520

    private var content: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("\(bot.name) Settings")
                .font(.ui(.lg, weight: .semibold))
                .padding(.bottom, 16)
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(spacing: 16) {
                        BotFace(drawing: store.botFaces[bind(\.shape).wrappedValue] ?? bot.drawing, color: bind(\.color).wrappedValue, side: 64)
                        BotFacePicker(shape: bind(\.shape), color: bind(\.color))
                    }
                    .frame(maxWidth: .infinity)
                    FormField("Name") { InputField("Name", text: bind(\.name)) }
                    FormField("Description", caption: "What it is for, in a line. It shows under its name.") {
                        InputField("What it is for", text: bind(\.description))
                    }
                    FormField("Instructions", caption: "AGENTS.md in its home folder, which it reads before every turn.") {
                        instructionsField
                    }
                    HStack(alignment: .top, spacing: 12) {
                        FormField("Model") {
                            Select(choices.map(\.label), selected: choices.firstIndex { $0.id == draft?.choice }) { pickChoice.wrappedValue = choices[$0].id }
                        }
                        if !efforts.isEmpty {
                            FormField("Reasoning") {
                                Select(efforts.map(ComposerView.effortLabel), selected: efforts.firstIndex(of: draft?.effort ?? "")) {
                                    draft?.effort = efforts[$0]
                                }
                            }
                            .frame(width: 140)
                        }
                    }
                    FormField("Access", caption: draft?.access.detail) {
                        Select(Access.allCases.map(\.label), selected: Access.allCases.firstIndex(of: draft?.access ?? bot.access)) {
                            draft?.access = Access.allCases[$0]
                        }
                    }
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Mute")
                                .font(.ui(.sm, weight: .medium))
                            Text("No alerts or notifications from it. It still works and shows what it says.")
                                .font(.ui(.xs))
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                        }
                        Spacer()
                        Switch(isOn: bind(\.muted))
                    }
                    .padding(.horizontal, 4)
                }
                .padding(.bottom, 4)
            }
            .frame(maxHeight: 720)
            .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 0) {
                ActionButton("Delete Bot", variant: .danger) {
                    store.editingBotID = nil
                    store.deletingBot = bot
                }
                Spacer()
                ActionButton("Cancel", variant: .ghost, margin: .sharing(8, at: 0, of: 2)) { store.editingBotID = nil }
                    .keyboardShortcut(.cancelAction)
                ActionButton("Save", variant: .primary, pending: saving, margin: .sharing(8, at: 1, of: 2)) { save() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!changed)
            }
            .padding(.top, 20)
        }
        .frame(width: Self.width, alignment: .leading)
        .padding(20)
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
            TextArea(instructionsPlaceholder, text: $editedInstructions, monospaced: true, lines: 4, maxLines: 10)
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
                    NavigationLink {
                        ChoiceList(title: "Model", options: choices.map(\.id), chosen: draft?.choice ?? "") { id in
                            choices.first { $0.id == id }?.label ?? id
                        } choose: { pickChoice.wrappedValue = $0 }
                        .glassBackButton()
                    } label: {
                        HStack(spacing: 16) {
                            Text("Model")
                            Spacer(minLength: 0)
                            Text(picked?.label ?? "")
                                .foregroundStyle(Color.themeMutedForeground)
                                .lineLimit(1)
                        }
                    }
                    if !efforts.isEmpty {
                        NavigationLink {
                            ChoiceList(
                                title: "Reasoning", options: efforts, chosen: draft?.effort ?? "", label: ComposerView.effortLabel,
                                symbol: ComposerView.effortSymbol
                            ) { draft?.effort = $0 }
                            .glassBackButton()
                        } label: {
                            let effort = draft?.effort ?? ""
                            LabeledContent("Reasoning") { SymbolValue(ComposerView.effortLabel(effort), symbol: ComposerView.effortSymbol(effort)) }
                        }
                    }
                    NavigationLink {
                        ChoiceList(title: "Access", options: Access.allCases, chosen: draft?.access ?? bot.access, label: \.label, symbol: \.symbol) {
                            draft?.access = $0
                        }
                        .glassBackButton()
                    } label: {
                        let access = draft?.access ?? bot.access
                        LabeledContent("Access") { SymbolValue(access.label, symbol: access.symbol) }
                    }
                } header: {
                    Text("Agent")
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
            .solidBar()
            .toolbar { GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() } }
            .bottomButton("Save", pending: saving, disabled: !changed) { save() }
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
        .solidBar()
        .glassBackButton()
    }
    #endif
}
