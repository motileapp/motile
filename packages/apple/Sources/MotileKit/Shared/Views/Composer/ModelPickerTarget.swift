import CMotileCore
import SwiftUI

/// A section of a model picker: an account's models, or for an agent that runs several providers'
/// models, those of one of them.
struct ModelChoices: Identifiable, Equatable {
    /// The agent's name, or the provider's.
    let title: String
    /// The account's name, where its agent has more than one.
    let name: String?
    let account: AgentAccount
    let provider: String?
    let models: [ModelInfo]

    var id: String { provider.map { "\(account.id)/\($0)" } ?? account.id }

    /// The models a search finds: each of its words in a model's, its provider's or its account's name, in any order.
    func matching(_ query: String) -> [ModelInfo] {
        guard !query.trimmingCharacters(in: .whitespaces).isEmpty else { return models }
        return Self.found(query, in: models.map(texts)).map { models[$0] }
    }

    /// What a search finds one of the models by.
    func texts(of model: ModelInfo) -> [String] {
        [model.name, model.shortName, account.name, account.agent.name, provider ?? ""]
    }

    /// Which rows the core's search finds, in order.
    static func found(_ query: String, in rows: [[String]]) -> [Int] {
        let request: [String: Any] = ["query": query, "rows": rows]
        guard let data = try? JSONSerialization.data(withJSONObject: request), let json = String(data: data, encoding: .utf8),
              let answer = json.withCString({ motile_model_search($0) }) else { return [] }
        defer { motile_free_string(answer) }
        return (try? JSONDecoder().decode([Int].self, from: Data(String(cString: answer).utf8))) ?? []
    }

    /// The account's usage limits. An OpenCode account's are of OpenCode's own plan, not of its other providers.
    func windows(on server: Server?) -> [LimitsReport.Window] {
        guard provider?.hasPrefix(account.agent.name) ?? true else { return [] }
        return server?.accountLimits[account.id] ?? []
    }

    /// The sections of the models the account runs of those `offered`, in the order they come.
    static func of(_ account: AgentAccount, amongSeveral several: Bool, offering offered: [ModelInfo]) -> [ModelChoices] {
        let models = offered.filter { $0.runs(under: account) }
        let name = several && !account.gateway ? account.name : nil
        var providers: [String?] = []
        for model in models where !providers.contains(model.provider) { providers.append(model.provider) }
        let byProvider = Dictionary(grouping: models, by: \.provider)
        return providers.map { provider in
            ModelChoices(title: provider ?? account.agent.name, name: name, account: account, provider: provider, models: byProvider[provider] ?? [])
        }
    }
}

/// An account's sections under one header, as the thread settings list them on iOS.
struct AccountChoices: Identifiable, Equatable {
    /// The most models listed in place. More open a page of their own, with a search.
    private static let mostInPlace = 15

    let account: AgentAccount
    /// The account's name, where its agent has more than one.
    let name: String?
    let sections: [ModelChoices]

    var id: String { account.id }
    var models: [ModelInfo] { sections.flatMap(\.models) }
    var opensPage: Bool { models.count > Self.mostInPlace }
    /// Whether each section says its provider, which one named as the agent alone needs not.
    var namesProviders: Bool { sections.count > 1 || sections.first?.title != account.agent.name }

    func windows(on server: Server?) -> [LimitsReport.Window] {
        sections.lazy.map { $0.windows(on: server) }.first { !$0.isEmpty } ?? []
    }

    /// The sections with the models a search finds, without those it finds none in.
    func matching(_ query: String) -> [(section: ModelChoices, models: [ModelInfo])] {
        sections.map { ($0, $0.matching(query)) }.filter { !$0.1.isEmpty }
    }

    static func of(_ choices: [ModelChoices]) -> [AccountChoices] {
        let filled = choices.filter { !$0.models.isEmpty }
        var accounts: [AgentAccount] = []
        for choice in filled where !accounts.contains(where: { $0.id == choice.account.id }) { accounts.append(choice.account) }
        return accounts.map { account in
            let sections = filled.filter { $0.account.id == account.id }
            return AccountChoices(account: account, name: sections.first?.name, sections: sections)
        }
    }
}

/// What a model picker shows and changes: the composer's thread or draft, or a bot's settings.
struct ModelPickerTarget {
    var choices: [ModelChoices]
    /// Where the accounts' limits come from.
    var server: Server?
    var model: ModelInfo?
    var account: AgentAccount?
    /// The model with its account, when its agent has more than one.
    var modelLabel: String
    var proxied = false
    var pinned = false
    /// Nil where the model has no efforts.
    var effort: String?
    /// The context window, where it has one to choose.
    var context: ModelContext?
    var contexts = true
    var access: Access
    /// How full the thread's context is, where it has one.
    var fill: ContextFill?
    /// The first nine models show the keys that pick them, and the picker follows them.
    var shortcuts = false
    let setModel: (ModelInfo, AgentAccount) -> Void
    let setEffort: (String) -> Void
    var setContext: (ModelContext) -> Void = { _ in }
    let setAccess: (Access) -> Void

    /// Whether it is the chosen model, on the chosen account.
    func runs(_ model: ModelInfo, on account: AgentAccount) -> Bool {
        model.id == self.model?.id && account.id == self.account?.id
    }

    /// The chosen account, as the ids of those whose models are listed.
    var chosenAccount: Set<String> { Set([account?.id].compactMap { $0 }) }
}

extension AppStore {
    /// What the composer's picker chooses for: its thread, or its draft.
    func composerPickerTarget(_ scope: ComposerScope) -> ModelPickerTarget {
        ModelPickerTarget(
            choices: composerChoices(scope), server: composerServer(scope), model: composerModel(scope), account: composerAccount(scope),
            modelLabel: composerModelLabel(scope), proxied: composerProxied(scope), pinned: composerPinned(scope),
            effort: composerEffort(scope), context: composerContext(scope), access: composerAccess(scope), fill: composerContextFill(scope),
            shortcuts: true,
            setModel: { [unowned self] in setModel($0, account: $1, in: scope) },
            setEffort: { [unowned self] in setEffort($0, in: scope) },
            setContext: { [unowned self] in setContext($0, in: scope) },
            setAccess: { [unowned self] in setAccess($0, in: scope) }
        )
    }
}
