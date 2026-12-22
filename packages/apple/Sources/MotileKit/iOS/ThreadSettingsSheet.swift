#if os(iOS)
import SwiftUI

/// What the Mac has around its composer, as a sheet: the model, the reasoning effort, how much
/// the agent may do without asking, how full its context is and where the thread works.
struct ThreadSettingsSheet: View {
    @Environment(AppStore.self) private var store
    @Environment(\.composerScope) private var scope
    @Environment(\.surface) private var surface
    /// The sections whose models are listed. The others are only their names until they are tapped.
    @State private var listed: Set<String> = []
    @State private var agent: Agent?
    @State private var tmpReasoning = false
    static let titleGap: CGFloat = 6
    /// The agent's logo in an account's header, and the gateway's symbol beside it.
    static let logoSize: IconSize = .sm

    var body: some View {
        @Bindable var store = store
        NavigationStack {
            List {
                models
                options
                context(store.composerContextFill(scope))
                if let project = store.composerProject(scope) {
                    workspace(project)
                }
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .navigationTitle("Thread Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                GlassToolbarItem(placement: .topBarLeading) { SheetCloseButton() }
            }
            .navigationDestination(isPresented: $tmpReasoning) {
                if let model = store.composerModel(scope) {
                    ChoiceList(
                        title: "Reasoning", options: model.effortChoices, chosen: store.composerEffort(scope) ?? "", label: ComposerView.effortLabel,
                        symbol: ComposerView.effortSymbol
                    ) { store.setEffort($0, in: scope) }
                    .glassBackButton()
                }
            }
            .onAppear { tmpReasoning = UserDefaults.standard.bool(forKey: "tmpReasoning") }
            .navigationDestination(isPresented: $store.showsBranches) {
                if let project = store.composerProject(scope) {
                    BranchPicker(project: project, base: store.draftUsesWorktree ? store.draftBase : nil)
                        .glassBackButton()
                }
            }
        }
        .presentationDragIndicator(.visible)
        .onAppear {
            listed = store.composerPickerTarget(scope).chosenSection
            agent = store.composerModel(scope)?.agent
        }
        .onChange(of: store.composerPickerJump) { _, jump in
            guard let jump else { return }
            store.composerPickerJump = nil
            let rows = store.composerChoices(scope).filter { listed.contains($0.id) }
                .flatMap { choice in choice.models.map { (choice.account, $0) } }
            guard rows.indices.contains(jump) else { return }
            store.setModel(rows[jump].1, account: rows[jump].0, in: scope)
        }
        .onChange(of: store.composerPickerProviderStep) { _, step in
            guard let step else { return }
            store.composerPickerProviderStep = nil
            let choices = store.composerChoices(scope)
            let agents = Agent.allCases.filter { agent in choices.contains { $0.account.agent == agent } }
            guard !agents.isEmpty else { return }
            let index = agent.flatMap { agents.firstIndex(of: $0) }
            let next = index.map { ($0 + step + agents.count) % agents.count } ?? (step > 0 ? 0 : agents.count - 1)
            agent = agents[next]
            listed = Set(choices.filter { $0.account.agent == agent }.map(\.id))
            tmpReasoning = false
            store.showsBranches = false
        }
    }

    private var models: some View {
        ModelChoiceSections(target: store.composerPickerTarget(scope), listed: $listed, agent: $agent)
    }

    private var options: some View {
        Section {
            if let model = store.composerModel(scope), !model.efforts.isEmpty {
                let effort = store.composerEffort(scope) ?? ""
                NavigationLink {
                    ChoiceList(
                        title: "Reasoning", options: model.effortChoices, chosen: effort, label: ComposerView.effortLabel,
                        symbol: ComposerView.effortSymbol
                    ) { store.setEffort($0, in: scope) }
                    .glassBackButton()
                } label: {
                    LabeledContent("Reasoning") { SymbolValue(ComposerView.effortLabel(effort), symbol: ComposerView.effortSymbol(effort)) }
                }
            }
            if let model = store.composerModel(scope), model.contexts.count > 1, let context = store.composerContext(scope) {
                Picker(
                    "Context window",
                    selection: Binding(get: { context.model }, set: { id in model.contexts.first { $0.model == id }.map { store.setContext($0, in: scope) } })
                ) {
                    ForEach(model.contexts) { Text($0.label).tag($0.model) }
                }
                .tint(Color.themePrimary)
            }
            NavigationLink {
                ChoiceList(title: "Access", options: Access.allCases, chosen: store.composerAccess(scope), label: \.label, symbol: \.symbol) {
                    store.setAccess($0, in: scope)
                }
                .glassBackButton()
            } label: {
                LabeledContent("Access") { SymbolValue(store.composerAccess(scope).label, symbol: store.composerAccess(scope).symbol) }
            }
            if let project = store.composerProject(scope) {
                server(project)
            }
        } header: {
            Text("Options")
        }
        .listRowBackground(surface.color(.box))
    }

    /// The thread's server, which a new thread whose project is on more than one picks.
    @ViewBuilder private func server(_ project: Project) -> some View {
        let copies = store.draftProjectCopies
        let groups = store.draftServerGroups
        if !copies.isEmpty {
            let picked = store.draftServerGroup
            let shown = picked.map { store.label(of: $0) } ?? store.server(project.serverID)?.shortName ?? ""
            let shownSymbol = picked?.symbol ?? store.server(project.serverID)?.icon.symbol ?? .server
            LabeledContent("Server") {
                Menu {
                    if groups.isEmpty {
                        serverChoices(copies, chosen: picked == nil ? project.id : nil)
                    } else {
                        Section("Server") { serverChoices(copies, chosen: picked == nil ? project.id : nil) }
                        Section("Server Group") {
                            ForEach(groups) { group in
                                choice(store.label(of: group), symbol: group.symbol, chosen: group.id == picked?.id) { store.setNewThreadGroup(group) }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 4) {
                        SymbolValue(shown, symbol: shownSymbol)
                        Image(.chevronsUpDown, size: .sm)
                    }
                    .foregroundStyle(Color.themePrimary)
                }
                .tint(Color.themeForeground)
            }
        } else if let server = store.server(project.serverID) {
            LabeledContent("Server", value: server.shortName)
        }
    }

    private func serverChoices(_ copies: [Project], chosen: String?) -> some View {
        ForEach(copies) { copy in
            if let server = store.server(copy.serverID) {
                choice(server.shortName, symbol: server.icon.symbol, chosen: copy.id == chosen) { store.setNewThreadServer(copy) }
            }
        }
    }

    /// A row of the Server menu, checked when it is where the draft starts.
    private func choice(_ title: String, symbol: Symbol, chosen: Bool, pick: @escaping () -> Void) -> some View {
        Toggle(isOn: Binding(get: { chosen }, set: { _ in pick() })) {
            Label(title, symbol: symbol)
        }
    }

    /// Where the thread works: the folder or a worktree of its own, and the branch
    /// checked out there. A thread that starts in a new worktree picks the branch it starts from.
    private func workspace(_ project: Project) -> some View {
        Section {
            DetailRow(detail: Detail(title: "Project", value: project.name))
            if project.worktree != nil {
                DetailRow(detail: Detail(title: "Works in", value: "Worktree"))
            } else if store.selectedThread != nil, project.branch != nil {
                DetailRow(detail: Detail(title: "Works in", value: "Local Checkout"))
            } else if store.selectedThread == nil, store.canUseWorktrees(of: project) {
                Picker("Works in", selection: Binding(get: { store.draftUsesWorktree }, set: { store.setDraftWorktree($0) })) {
                    Text("Current Checkout").tag(false)
                    Text("New Worktree").tag(true)
                }
                .tint(Color.themePrimary)
            } else if store.selectedThread == nil, project.branch != nil, project.git?.hasCommit == false {
                DetailRow(detail: Detail(title: "Works in", value: "Current Checkout"))
            }
            let startsInWorktree = store.draftUsesWorktree
            if let branch = startsInWorktree ? store.draftBase : project.branch {
                let title = startsInWorktree ? "Starts from" : "Branch"
                let value = startsInWorktree ? store.draftStart ?? branch : branch
                if project.worktree == nil, store.canSwitchBranches(of: project) {
                    Button {
                        store.showBranches(of: project)
                    } label: {
                        HStack(spacing: 8) {
                            DetailRow(detail: Detail(title: title, value: value))
                            Image(.chevronRight, size: .sm)
                                .foregroundStyle(Color.themeMutedStrongerForeground)
                        }
                        .foregroundStyle(Color.themeForeground)
                    }
                } else {
                    DetailRow(detail: Detail(title: title, value: value))
                }
            }
        } header: {
            Text("Workspace")
        } footer: {
            if store.selectedThread == nil, let branch = project.branch, project.git?.hasCommit == false {
                Text("A worktree can start once \(branch) has a commit.")
                    .foregroundStyle(Color.themeMutedForeground)
            }
        }
        .listRowBackground(surface.color(.box))
    }

    /// The tokens the thread's session holds of its context window, over the part they fill.
    private func context(_ fill: ContextFill) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    let tokens = Text(verbatim: fill.tokens).foregroundStyle(Color.themeForeground)
                    Text("\(tokens)\(fill.window.map { " / \($0)" } ?? "")")
                        .foregroundStyle(Color.themeMutedForeground)
                    Spacer()
                    if let used = fill.used {
                        Text(verbatim: used)
                            .foregroundStyle(Color.themeForeground)
                    }
                }
                if let percent = fill.usedPercent {
                    LimitPill(usedPercent: percent, color: fill.tone.color)
                        .padding(.bottom, 4)
                }
            }
            .padding(.vertical, 4)
        } header: {
            Text("Context")
        }
        .listRowBackground(surface.color(.box))
    }
}

/// Words with their symbol before them, as a row's value or a choice.
struct SymbolValue: View {
    let title: String
    let symbol: Symbol

    init(_ title: String, symbol: Symbol) {
        self.title = title
        self.symbol = symbol
    }

    var body: some View {
        HStack(spacing: 8) {
            Image(symbol, size: .md)
            Text(title)
        }
    }
}

/// A setting's options on a page of their own, drawn like the sheet's list. Picking one goes back.
struct ChoiceList<Option: Hashable>: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.surface) private var surface
    let title: String
    let options: [Option]
    let chosen: Option
    let label: (Option) -> String
    /// What each one's symbol is; none for options without one.
    var symbol: ((Option) -> Symbol)?
    let choose: (Option) -> Void

    var body: some View {
        List {
            Section {
                ForEach(options, id: \.self) { option in
                    Button {
                        choose(option)
                        dismiss()
                    } label: {
                        HStack {
                            Group {
                                if let symbol {
                                    SymbolValue(label(option), symbol: symbol(option))
                                } else {
                                    Text(label(option))
                                }
                            }
                            .foregroundStyle(Color.themeForeground)
                            Spacer()
                            if option == chosen {
                                Image(.check, size: .md)
                                    .foregroundStyle(Color.themeForeground)
                            }
                        }
                    }
                }
            }
            .listRowBackground(surface.color(.box))
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Color.themeBackground.ignoresSafeArea())
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// The models of each account under its agent's logo, its name and the limits it has used, or for an
/// agent that runs several providers' models, each provider's, listed once their header is tapped:
/// the thread settings', and a bot's.
struct ModelChoiceSections: View {
    @Environment(\.surface) private var surface
    let target: ModelPickerTarget
    /// The sections whose models are listed. The others are only their names until they are tapped.
    @Binding var listed: Set<String>
    @Binding var agent: Agent?

    var body: some View {
        let current = target.model
        let account = target.account
        ForEach(target.choices) { choices in
            let id = choices.account.id
            let listsModels = listed.contains(choices.id)
            if !choices.models.isEmpty {
                Section {
                    ForEach(listsModels ? choices.models : []) { model in
                        Button {
                            target.setModel(model, choices.account)
                        } label: {
                            HStack {
                                Text(model.shortName)
                                    .foregroundStyle(Color.themeForeground)
                                Spacer()
                                if model.id == current?.id && id == account?.id {
                                    Image(.check, size: .md)
                                        .foregroundStyle(Color.themeForeground)
                                }
                            }
                        }
                    }
                } header: {
                    Button {
                        agent = choices.account.agent
                        withAnimation { _ = listed.remove(choices.id) ?? listed.insert(choices.id).memberAfterInsert }
                    } label: {
                        VStack(alignment: .leading, spacing: 12) {
                            HStack(spacing: ThreadSettingsSheet.titleGap) {
                                AgentIcon(agent: choices.account.agent, size: ThreadSettingsSheet.logoSize)
                                // "Claude Code", the gateway's symbol, then the account its bars are from, a step quieter.
                                HStack(spacing: 0) {
                                    Text(verbatim: choices.title)
                                        .gatewayMarked(choices.account.gateway, fontSize: .lg, size: ThreadSettingsSheet.logoSize)
                                        .layoutPriority(1)
                                    if let name = choices.name {
                                        Text(verbatim: " · ")
                                            .foregroundStyle(Color.themeMutedStrongerForeground)
                                        Text(verbatim: name)
                                            .truncationMode(.middle)
                                    }
                                    if let next = target.server?.nextAccounts[id] {
                                        Text(verbatim: " · ")
                                            .foregroundStyle(Color.themeMutedStrongerForeground)
                                        Text(verbatim: next)
                                            .foregroundStyle(Color.themeMutedForeground)
                                            .truncationMode(.middle)
                                    }
                                }
                                .lineLimit(1)
                                Spacer()
                                Image(.chevronDown, size: .sm)
                                    .rotationEffect(.degrees(listsModels ? 180 : 0))
                            }
                            let windows = choices.windows(on: target.server)
                            if !windows.isEmpty {
                                LimitPills(windows: windows)
                                    .padding(.bottom, 8)
                            }
                        }
                        .frame(minHeight: 32)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                .listRowBackground(surface.color(.box))
            }
        }
    }
}

/// A model's rows in a form: the model under its agent's logo, which opens the models as the
/// thread settings list them, its reasoning and its access. A bot's settings, and the New Bot sheet.
struct ModelSettingsRows: View {
    let target: ModelPickerTarget
    @State private var listed: Set<String> = []
    @State private var agent: Agent?

    var body: some View {
        NavigationLink {
            list
        } label: {
            LabeledContent("Model") {
                HStack(spacing: 6) {
                    if let model = target.model {
                        AgentIcon(agent: model.agent, size: .md)
                    }
                    Text(target.modelLabel)
                        .lineLimit(1)
                }
            }
        }
        if let model = target.model, !model.efforts.isEmpty {
            let effort = target.effort ?? ""
            NavigationLink {
                ChoiceList(
                    title: "Reasoning", options: model.effortChoices, chosen: effort, label: ComposerView.effortLabel,
                    symbol: ComposerView.effortSymbol
                ) { target.setEffort($0) }
                .glassBackButton()
            } label: {
                LabeledContent("Reasoning") { SymbolValue(ComposerView.effortLabel(effort), symbol: ComposerView.effortSymbol(effort)) }
            }
        }
        NavigationLink {
            ChoiceList(title: "Access", options: Access.allCases, chosen: target.access, label: \.label, symbol: \.symbol) { target.setAccess($0) }
                .glassBackButton()
        } label: {
            LabeledContent("Access") { SymbolValue(target.access.label, symbol: target.access.symbol) }
        }
    }

    private var list: some View {
        List {
            ModelChoiceSections(target: target, listed: $listed, agent: $agent)
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Color.themeBackground.ignoresSafeArea())
        .navigationTitle("Model")
        .navigationBarTitleDisplayMode(.inline)
        .glassBackButton()
        .onAppear {
            if listed.isEmpty { listed = target.chosenSection }
        }
    }
}
#endif
