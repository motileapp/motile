package app.motile.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.padding
import app.motile.theme.IconSize
import app.motile.ui.Icon
import app.motile.LocalCloseSheet
import app.motile.LocalStore
import app.motile.core.AccountSignIn
import app.motile.core.ProviderSignIn
import app.motile.core.ThreadSignIn
import app.motile.platform.Symbol
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.SheetBarButton
import app.motile.ui.Text

/**
 * Signs an agent's account in again once its sign-in stopped working, and has the thread's agent
 * go on. The agent signs in here, as its account's sheet does, OpenCode to its providers; on a
 * server too old for it, with a command run on the server.
 */
@Composable
fun SignInAgainSheet(request: ThreadSignIn) {
    val store = LocalStore.current
    val close = LocalCloseSheet.current
    val providers = remember { ProviderSignIn() }
    val signIn = providers.signIn
    val server = store.server(store.threads[request.threadID]?.serverID)
    val account = server?.agentAccounts?.firstOrNull { it.id == request.accountID }
    val agentName = account?.agent?.title ?: "the provider"
    val serverName = server?.shortName ?: "its server"
    val signsInHere = account != null && server.signsIn(account.agent)
    val signsInToProviders = signsInHere && account.agent.signsInToProviders
    val signedInAs = (signIn.step as? AccountSignIn.Step.SignedIn)?.who
    val signedIn = signedInAs != null
    // The agent, and the account when the agent has several of its own on the server.
    val accountTitle = when {
        account == null -> agentName
        server.agentAccounts.count { it.agent == account.agent && !it.gateway } > 1 -> "$agentName (${account.name})"
        else -> agentName
    }
    val message = "$accountTitle on $serverName was signed out, so the agent stopped. Sign in again and it goes on where it left off."
    val caption = when {
        !signsInHere -> "Run it in a terminal on $serverName, then continue."
        signsInToProviders && !signedIn -> "Opens ${AccountSignIn.page(account.agent)}."
        else -> "Continue has the agent go on where it left off."
    }

    fun loadProviders() {
        if (account != null) providers.load(account, server, store)
    }

    fun start() {
        if (!signsInHere || signIn.step != AccountSignIn.Step.Idle) return
        if (signsInToProviders) return loadProviders()
        signIn.start(account, server, store) {}
    }

    fun finish() {
        if (account == null) return
        signIn.finish(account, store) {}
    }

    fun goOn() {
        close()
        store.continueThread()
    }

    LaunchedEffect(Unit) { start() }
    DisposableEffect(Unit) { onDispose { signIn.cancel(store) } }
    val trailing: (@Composable () -> Unit)? = if (signedIn || !signsInHere) {
        { SheetBarButton("Continue", onClick = ::goOn) }
    } else null
    val palette = LocalPalette.current
    ProviderSignInPages(
        providers,
        load = ::loadProviders,
        start = { form -> if (account != null) providers.start(form, account, server, store) {} },
        finish = { if (account != null) providers.finish(account, server, store) {} },
    ) {
        Column(Modifier.fillMaxSize()) {
            CompositionLocalProvider(LocalBarBack provides null) { SettingsBar("Sign In to $agentName", trailing) }
            SettingsList(Modifier.weight(1f), fadesEdges = true) {
                if (signsInHere && account != null) {
                    group(bare = true) { row { Text(message, Modifier.padding(horizontal = 16.dp), size = NOTE_TEXT, color = palette.mutedForeground) } }
                    if (signsInToProviders) {
                        providersGroup(providers, caption, header = null, load = ::loadProviders) {
                            providers.signOut(it, account, server, store)
                        }
                    } else if (signedInAs != null) {
                        group(footer = caption) {
                            row {
                                SettingsRow {
                                    Icon(Symbol.Check, IconSize.Md, color = palette.success)
                                    RowText("Signed in as $signedInAs", color = palette.foreground, maxLines = 1)
                                }
                            }
                        }
                    } else {
                        signInGroups(signIn, account.agent, start = ::start, finish = ::finish)
                    }
                    return@SettingsList
                }
                group(
                    headerContent = { Text(message, size = NOTE_TEXT, weight = FontWeight.Medium, color = palette.mutedForeground) },
                    footer = caption,
                ) {
                    if (account != null) {
                        row {
                            SettingsRow {
                                SelectionContainer(Modifier.weight(1f)) {
                                    Text(account.signInCommand, style = Theme.uiMono(TextSize.Sm), color = palette.foreground)
                                }
                            }
                        }
                        row { SettingsPressRow({ shareText(account.signInCommand) }) { SettingsActionLabel("Share Command", Symbol.Share) } }
                    }
                }
            }
            if (signsInHere && !signsInToProviders && signIn.pastesCode) {
                SettingsBottomButton("Sign In", pending = signIn.finishing, disabled = !signIn.canFinish, onClick = ::finish)
            }
        }
    }
}
