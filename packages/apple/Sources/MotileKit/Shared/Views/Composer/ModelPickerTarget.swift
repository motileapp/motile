import SwiftUI

/// What a model picker shows and changes: the composer's thread or draft, or a bot's settings.
struct ModelPickerTarget {
    var choices: [(title: String, name: String?, account: AgentAccount, models: [ModelInfo])]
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
