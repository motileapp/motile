package app.motile.thread

import app.motile.core.Access
import app.motile.core.AgentAccount
import app.motile.core.AppStore
import app.motile.core.ComposerScope
import app.motile.core.ModelContext
import app.motile.core.ModelInfo
import app.motile.core.Server

/** What the model picker shows and changes: the model and its account, the reasoning effort and the access. */
interface ModelSettings {
    /** The server whose accounts' limits the picker shows. */
    val server: Server?
    val choices: List<AppStore.ModelChoice>
    val accountChoices: List<AppStore.AccountChoices> get() = AppStore.AccountChoices.of(choices)
    val model: ModelInfo?
    val account: AgentAccount?
    /** "" where the agent applies its own default, and null where the model has no efforts. */
    val effort: String?
    val access: Access
    /** The context window, where there is one to choose. */
    val context: ModelContext? get() = null

    fun setModel(model: ModelInfo, account: AgentAccount)
    fun setEffort(effort: String)
    fun setAccess(access: Access)
    fun setContext(context: ModelContext) {}
}

/** The composer's thread or draft, as its settings sheet changes it. */
class ComposerModelSettings(private val store: AppStore, private val scope: ComposerScope) : ModelSettings {
    override val server: Server? get() = store.composerServer(scope)
    override val choices: List<AppStore.ModelChoice> get() = store.composerChoices(scope)
    override val model: ModelInfo? get() = store.composerModel(scope)
    override val account: AgentAccount? get() = store.composerAccount(scope)
    override val effort: String? get() = store.composerEffort(scope)
    override val access: Access get() = store.composerAccess(scope)
    override val context: ModelContext? get() = store.composerContext(scope)

    override fun setModel(model: ModelInfo, account: AgentAccount) = store.setModel(model, account, scope)
    override fun setEffort(effort: String) = store.setEffort(effort, scope)
    override fun setAccess(access: Access) = store.setAccess(access, scope)
    override fun setContext(context: ModelContext) = store.setContext(context, scope)
}
