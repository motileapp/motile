package app.motile.settings

import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AccountSignIn
import app.motile.core.Agent
import app.motile.core.AgentAccount
import app.motile.core.ProviderSignIn
import app.motile.core.Server
import app.motile.core.SignInForm
import app.motile.layout.KeyboardFocus
import app.motile.platform.Platform
import app.motile.platform.Symbol
import app.motile.theme.ControlSize
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.SheetBarButton
import app.motile.ui.beside
import app.motile.ui.InputField
import app.motile.ui.HoldsModal
import app.motile.ui.InputVariant
import app.motile.ui.LocalCloseModal
import app.motile.ui.Text
import kotlinx.coroutines.delay
import java.util.UUID

/** An account the settings add or change, on its server. */
data class EditedAccount(val server: Server, val account: AgentAccount, val signsIn: Boolean = false) {
    val id: String get() = "${server.id}/${account.id}"
}

/** How long after the last letter of a folder its providers are read, in milliseconds. */
private const val FOLDER_TYPED = 400L

/** A variable as the account's sheet edits it. */
private class EditedVariable(variable: AgentAccount.Variable) {
    val id: String = UUID.randomUUID().toString()
    var variable by mutableStateOf(variable)
}

/**
 * An account of an agent to add or change: its name, the folder its sign-in is kept in, and the
 * variables its agent is given, with the way to sign it in.
 */
@Composable
fun AgentAccountSheet(server: Server, initial: AgentAccount, startsSignIn: Boolean = false) {
    val store = LocalStore.current
    val close = LocalCloseModal.current
    var account by remember { mutableStateOf(initial) }
    val variables = remember { mutableStateListOf<EditedVariable>().apply { addAll(initial.variables.map(::EditedVariable)) } }
    var saving by remember { mutableStateOf(false) }
    var suggestedFolder by remember { mutableStateOf("") }
    var copied by remember { mutableStateOf(false) }
    var copies by remember { mutableIntStateOf(0) }
    val providers = remember { ProviderSignIn() }
    val signIn = providers.signIn
    // The account as signing in saved it, until something else changes.
    var savedBySignIn by remember { mutableStateOf<AgentAccount?>(null) }
    var signingIn by remember { mutableStateOf(false) }
    val installed = Agent.entries.filter { server.agents[it] != null }
    val isNew = account.id.isEmpty()
    val title = if (isNew) "New Account" else "${account.agent.title} Account"
    val canSave = account.name.isNotBlank()
    val edited = account.copy(
        variables = variables.map { it.variable }.filter { it.name.isNotBlank() },
        sharesSessions = account.agent == Agent.Codex && account.sharesSessions,
    )
    // Signing in saved everything the form has, so there is nothing left to save or to throw away.
    val savedAsIs = savedBySignIn == edited
    val canSubmit = savedAsIs || (canSave && !saving)
    // The agent signs in here, unless the server is too old for it: then with a command.
    val signsInHere = server.signsIn(account.agent)
    val signsInToProviders = signsInHere && account.agent.signsInToProviders
    val step = signIn.step
    val signedInAs = (step as? AccountSignIn.Step.SignedIn)?.who
        ?: initial.signedInAs?.takeIf { account.folder == initial.folder }
    val signInCaption = when {
        savedAsIs -> "Signing in saved the account."
        else -> "Opens ${AccountSignIn.page(account.agent)}. Signing in saves the account on ${server.shortName}."
    }

    LaunchedEffect(account.folder, account.agent) {
        signIn.cancel(store)
        if (!signsInToProviders) return@LaunchedEffect
        providers.forget()
        if (account.folder != initial.folder) delay(FOLDER_TYPED)
        providers.load(edited, server, store)
    }
    DisposableEffect(Unit) { onDispose { signIn.cancel(store) } }
    HoldsModal(saving || signIn.finishing)
    // Fills a new account's folder from its name until the folder is typed by hand.
    LaunchedEffect(account.name, account.agent) {
        if (!isNew || signIn.step != AccountSignIn.Step.Idle || (account.folder.isNotEmpty() && account.folder != suggestedFolder)) return@LaunchedEffect
        suggestedFolder = account.suggestedFolder(server.agentAccounts)
        account = account.copy(folder = suggestedFolder)
    }
    LaunchedEffect(copies) {
        if (!copied) return@LaunchedEffect
        delay(1200)
        copied = false
    }

    fun saved(saved: AgentAccount, id: String) {
        account = account.copy(id = id)
        savedBySignIn = saved.copy(id = id)
    }

    fun startSignIn() {
        val starting = edited
        signIn.start(starting, server, store) { saved(starting, it) }
    }

    LaunchedEffect(Unit) {
        if (!startsSignIn || !signsInHere) return@LaunchedEffect
        if (signsInToProviders) return@LaunchedEffect providers.add()
        if (signIn.step == AccountSignIn.Step.Idle) startSignIn()
    }

    fun finishSignIn() {
        val finishing = edited
        signIn.finish(finishing, store) { saved(finishing, it) }
    }

    fun loadProviders() = providers.load(edited, server, store)

    fun startProviderSignIn(form: SignInForm) {
        val starting = edited
        providers.start(form, starting, server, store) { saved(starting, it) }
    }

    fun finishProviderSignIn() {
        val finishing = edited
        providers.finish(finishing, server, store) { saved(finishing, it) }
    }

    fun save() {
        saving = true
        store.saveAgentAccount(edited, server) { kept ->
            saving = false
            if (kept) close()
        }
    }

    // What the action key in the form's fields does: what its bar's button does.
    fun submit() {
        if (savedAsIs) close() else save()
    }

    val trailing: @Composable () -> Unit = {
        if (savedAsIs) SheetBarButton("Done") { close() }
        else SheetBarButton("Save", pending = saving, disabled = !canSave) { save() }
    }
    ProviderSignInPages(
        providers, canFinish = canSave, load = ::loadProviders, start = ::startProviderSignIn, finish = ::finishProviderSignIn,
    ) {
    PushedPage(signingIn, base = {
    Column(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar(title, trailing) }
        SettingsList(Modifier.weight(1f)) {
            if (isNew && installed.size > 1) {
                group {
                    row { SettingsPicker("Provider", installed.map { it.title to it }, account.agent) { account = account.copy(agent = it) } }
                }
            }
            group(header = "Name") {
                row { SettingsField("Personal", account.name, { account = account.copy(name = it) }, onSubmit = ::submit, ready = canSubmit, last = false) }
            }
            group(header = "Folder", footer = "Where its sign-in is kept, as ${account.folderVariable}. Empty for ${account.usualFolder}.") {
                row {
                    SettingsField(
                        account.usualFolder, account.folder, { account = account.copy(folder = it) }, monospaced = true,
                        onSubmit = ::submit, ready = canSubmit, last = variables.isEmpty(),
                    )
                }
            }
            if (account.agent == Agent.Codex) {
                group(footer = "The folder keeps only the sign-in. Threads move between the two and go on where they were.") {
                    row {
                        SettingsToggle("Share sessions with ${account.usualFolder}", account.sharesSessions) { account = account.copy(sharesSessions = it) }
                    }
                }
            }
            group(
                header = "Variables",
                footer = "Given to its agent: an API key or a router. A sensitive value stays on ${server.shortName} and is never shown again.",
            ) {
                for (edited in variables) row {
                    val kept = edited.variable.sensitive && account.variables.any { it.name == edited.variable.name && it.sensitive }
                    VariableRow(edited, kept, server, ::submit, canSubmit, last = edited == variables.last()) { variables.remove(edited) }
                }
                row {
                    SettingsPressRow({ variables.add(EditedVariable(AgentAccount.Variable("", "", sensitive = true))) }) {
                        SettingsActionLabel("Add Variable", Symbol.Plus)
                    }
                }
            }
            if (signsInToProviders) {
                providersGroup(providers, signInCaption, enabled = canSave, load = ::loadProviders) {
                    providers.signOut(it, edited, server, store)
                }
            } else if (signsInHere) {
                group(header = "Sign In", footer = signInCaption, failure = signIn.error) {
                    signInRows(signedInAs, canFinish = canSave) { signingIn = true }
                }
            } else group(header = "Sign In", footer = "Run it in a terminal on ${server.shortName}. Who is signed in shows in the list once the provider says.") {
                row {
                    SettingsRow {
                        SelectionContainer(Modifier.weight(1f)) {
                            Text(account.signInCommand, style = Theme.uiMono(TextSize.Sm), color = LocalPalette.current.foreground)
                        }
                    }
                }
                row {
                    SettingsPressRow({
                        Platform.copy(account.signInCommand)
                        copied = true
                        copies += 1
                    }) {
                        SettingsActionLabel(if (copied) "Copied" else "Copy Command", if (copied) Symbol.Check else Symbol.Copy)
                    }
                }
                row { SettingsPressRow({ shareText(account.signInCommand) }) { SettingsActionLabel("Share Command", Symbol.Share) } }
            }
        }
    }
    }) {
        SignInPage(signIn, account.agent, canFinish = canSave, start = ::startSignIn, finish = ::finishSignIn) { signingIn = false }
    }
    }
}

/** A variable's name and value, with whether the value is sensitive and the way to take it out. */
@Composable
private fun VariableRow(edited: EditedVariable, kept: Boolean, server: Server, submit: () -> Unit, ready: Boolean, last: Boolean, remove: () -> Unit) {
    val variable = edited.variable
    SettingsRow {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Box(Modifier.fillMaxWidth().height(ControlSize.Small.height)) {
                InputField(
                    "NAME", variable.name, { edited.variable = variable.copy(name = it) }, variant = InputVariant.Bare, size = ControlSize.Small,
                    monospaced = true, keyboardOptions = plainKeyboard, onSubmit = submit, ready = ready, last = false,
                )
            }
            Box(Modifier.fillMaxWidth().height(ControlSize.Regular.height)) {
                InputField(
                    if (kept) "••••••••" else "value", variable.value, { edited.variable = variable.copy(value = it) }, variant = InputVariant.Bare,
                    monospaced = true, secure = variable.sensitive, keyboardOptions = plainKeyboard, onSubmit = submit, ready = ready, last = last,
                )
            }
        }
        Row {
            ActionButton(
                icon = if (variable.sensitive) Symbol.EyeOff else Symbol.Eye,
                help = if (variable.sensitive) "Sensitive: hidden and kept on ${server.shortName}" else "Shown: mark it sensitive",
                selected = variable.sensitive, margin = beside(end = 4.dp),
            ) { edited.variable = variable.copy(sensitive = !variable.sensitive) }
            ActionButton(icon = Symbol.X, help = "Remove the variable", margin = beside(start = 4.dp), onClick = remove)
        }
    }
}

internal fun shareText(text: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    Platform.context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
