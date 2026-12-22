package app.motile.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.core.AccountSignIn
import app.motile.core.Agent
import app.motile.core.Loaded
import app.motile.core.ProviderSignIn
import app.motile.core.SignInField
import app.motile.core.SignInForm
import app.motile.core.SignInMethod
import app.motile.core.SignInProvider
import app.motile.core.SignInProvider.Companion.matching
import app.motile.layout.KeyboardFocus
import app.motile.platform.Symbol
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.ui.ActionButton
import app.motile.ui.ButtonVariant
import app.motile.ui.Chip
import app.motile.ui.Spinner

/** The providers an OpenCode account is signed in to, with the way out of each, and the row that adds one. */
fun SettingsGroups.providersGroup(
    providers: ProviderSignIn, footer: String, enabled: Boolean = true, header: String? = "Sign In", load: () -> Unit, signOut: (SignInProvider) -> Unit,
) {
    val read = providers.providers
    group(header = header, footer = footer, failure = (read as? Loaded.Failed)?.message ?: providers.error) {
        when (read) {
            Loaded.Loading -> row { LoadingRow() }
            is Loaded.Failed -> row { TryAgainRow(load) }
            is Loaded.Ready -> {
                val signedIn = providers.signedIn
                if (signedIn.isEmpty()) row {
                    SettingsRow { RowText("Not signed in. OpenCode's free models work without it.", color = LocalPalette.current.mutedForeground) }
                }
                for (provider in signedIn) row { SignedInRow(provider, providers.signingOut) { signOut(provider) } }
            }
        }
        row { SettingsPressRow(providers::add, enabled = enabled) { SettingsActionLabel("Add a Provider", Symbol.Plus) } }
    }
}

@Composable
private fun LoadingRow() {
    SettingsRow { Spinner(IconSize.Md, color = LocalPalette.current.mutedForeground) }
}

@Composable
private fun TryAgainRow(load: () -> Unit) {
    SettingsPressRow(load) { SettingsActionLabel("Try Again", Symbol.RotateCw) }
}

@Composable
private fun SignedInRow(provider: SignInProvider, signingOut: String?, signOut: () -> Unit) {
    SettingsRow {
        RowText(provider.name, Modifier.weight(1f), color = LocalPalette.current.foreground, maxLines = 1)
        if (!provider.signsOut) return@SettingsRow
        ActionButton(
            "Sign Out", variant = ButtonVariant.Secondary, pending = signingOut == provider.id, disabled = signingOut != null && signingOut != provider.id,
            onClick = signOut,
        )
    }
}

/** `base`, the account's page, with the pages that sign it in to a provider slid in over it. */
@Composable
fun ProviderSignInPages(
    providers: ProviderSignIn, canFinish: Boolean = true, load: () -> Unit, start: (SignInForm) -> Unit, finish: () -> Unit, base: @Composable () -> Unit,
) {
    val store = LocalStore.current
    val back = { providers.back(store) }
    PushedPages(providers.pages, base) { page ->
        CompositionLocalProvider(LocalBarBack provides back) {
            when (page) {
                ProviderSignIn.Page.Providers -> ProviderList(providers.providers, load) { providers.pick(it, start) }
                is ProviderSignIn.Page.Methods -> MethodList(page.provider) { providers.pick(page.provider, it, start) }
                is ProviderSignIn.Page.Form -> {
                    val fillsIn = page.asks && providers.signIn.step !is AccountSignIn.Step.Waiting
                    if (fillsIn) FormPage(page.form, providers.signIn, canFinish) { start(page.form) }
                    else SignInStepsPage(signInTitle(page.form.provider), providers.signIn, Agent.OpenCode, canFinish, { start(page.form) }, finish)
                }
            }
        }
    }
    BackHandler(enabled = providers.pages.isNotEmpty(), onBack = back)
}

private fun signInTitle(provider: SignInProvider) = "Sign In to ${provider.name}"

/** Every provider the search finds, once they are read. */
@Composable
private fun ProviderList(providers: Loaded<List<SignInProvider>>, load: () -> Unit, pick: (SignInProvider) -> Unit) {
    var query by remember { mutableStateOf("") }
    val found = remember(providers, query) { providers.value?.matching(query) }
    val list = rememberLazyListState()
    LaunchedEffect(query) { list.scrollToItem(0) }
    DisposableEffect(Unit) { onDispose { KeyboardFocus.editable = false } }
    Column(Modifier.fillMaxSize()) {
        SettingsBar("Add a Provider")
        SettingsSearchField("Search providers", query, { query = it })
        if (found.isNullOrEmpty()) {
            SettingsList(Modifier.weight(1f)) {
                when (providers) {
                    Loaded.Loading -> group { row { LoadingRow() } }
                    is Loaded.Failed -> group(failure = providers.message) { row { TryAgainRow(load) } }
                    is Loaded.Ready -> note("No provider matches")
                }
            }
            return@Column
        }
        LazyColumn(Modifier.weight(1f), state = list, contentPadding = listPadding) {
            settingsTiles(found, key = { it.id }) { provider ->
                SettingsLink({ pick(provider) }, enabled = provider.methods.isNotEmpty()) {
                    RowText(provider.name, Modifier.weight(1f), maxLines = 1)
                    if (provider.signedIn) Chip("Signed in", muted = true)
                }
            }
        }
    }
}

/** The ways to sign in to a provider that has several. */
@Composable
private fun MethodList(provider: SignInProvider, pick: (SignInMethod) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        SettingsBar(signInTitle(provider))
        SettingsList(Modifier.weight(1f)) {
            group {
                for (method in provider.methods) row { SettingsLink({ pick(method) }) { RowText(method.name, Modifier.weight(1f)) } }
            }
        }
    }
}

/** What a way to sign in asks for, and the button that goes on with it. */
@Composable
private fun FormPage(form: SignInForm, signIn: AccountSignIn, canFinish: Boolean, start: () -> Unit) {
    val ready = form.filled && canFinish
    Column(Modifier.fillMaxSize()) {
        SettingsBar(signInTitle(form.provider))
        SettingsList(Modifier.weight(1f), fadesEdges = true) {
            val lastTyped = form.shown.lastOrNull { it.options.isEmpty() }
            for (field in form.shown) {
                val picked = field.options.isNotEmpty()
                group("field ${field.key}", header = field.name.takeUnless { picked }, footer = field.description) {
                    row { if (picked) FieldPicker(form, field) else FieldLine(form, field, last = field == lastTyped, ready, start) }
                }
            }
            signIn.error?.let { group("error", failure = it) {} }
        }
        SettingsBottomButton("Sign In", pending = signIn.step == AccountSignIn.Step.Starting, disabled = !ready, onClick = start)
    }
}

@Composable
private fun FieldPicker(form: SignInForm, field: SignInField) {
    SettingsPicker(field.name, field.options.map { it.name to it.value }, form.value(field), placeholder = "Choose") { form.set(field, it) }
}

@Composable
private fun FieldLine(form: SignInForm, field: SignInField, last: Boolean, ready: Boolean, submit: () -> Unit) {
    SettingsField(
        field.placeholder ?: "", form.value(field), { form.set(field, it) }, secure = field.secret, onSubmit = submit, ready = ready, last = last,
    )
}
