package app.motile.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** A provider of models an OpenCode account can sign in to. */
data class SignInProvider(
    val id: String,
    val name: String,
    /** The account's models can come from it now. */
    val signedIn: Boolean,
    /** The account keeps a sign-in of it that can be forgotten. One from a variable stays. */
    val signsOut: Boolean,
    val methods: List<SignInMethod>,
) {
    constructor(json: JSON) : this(
        id = json.string("id"),
        name = json.string("name"),
        signedIn = json.bool("signed_in"),
        signsOut = json.bool("signs_out"),
        methods = json.objects("methods").map(::SignInMethod),
    )

    companion object {
        /** Those whose name or id has every word of the search, in the order given. */
        fun List<SignInProvider>.matching(query: String): List<SignInProvider> {
            val words = query.split(' ').filter { it.isNotEmpty() }
            return filter { provider -> words.all { provider.name.contains(it, ignoreCase = true) || provider.id.contains(it, ignoreCase = true) } }
        }
    }
}

/** A way to sign in to a provider: with an API key, or on a page. */
data class SignInMethod(val id: String, val name: String, val fields: List<SignInField>) {
    constructor(json: JSON) : this(json.string("id"), json.string("name"), json.objects("fields").map(::SignInField))

    /** The fields asked for while they hold `values`: one that depends on another only while that one is asked for and holds its value. */
    fun shown(values: Map<String, String>): List<SignInField> = fields.fold(emptyList()) { shown, field ->
        val condition = field.onlyWhen ?: return@fold shown + field
        val holds = shown.any { it.key == condition.key } && values[condition.key] == condition.value
        if (holds) shown + field else shown
    }
}

data class SignInField(
    val key: String,
    val name: String,
    val description: String?,
    val placeholder: String?,
    /** What it holds before the user changes it. */
    val value: String,
    /** What it can be picked from. Empty for one that is typed. */
    val options: List<Option>,
    /** Hidden as it is typed. */
    val secret: Boolean,
    val required: Boolean,
    val onlyWhen: Condition?,
) {
    data class Option(val value: String, val name: String)

    /** The field `key` holds `value`. */
    data class Condition(val key: String, val value: String)

    constructor(json: JSON) : this(
        key = json.string("key"),
        name = json.string("name"),
        description = json.optionalString("description"),
        placeholder = json.optionalString("placeholder"),
        value = json.string("value"),
        options = json.objects("options").map { Option(it.string("value"), it.string("name")) },
        secret = json.bool("secret"),
        required = json.bool("required"),
        onlyWhen = json.obj("only_when")?.let { Condition(it.string("key"), it.string("value")) },
    )
}

/** What a way to sign in to a provider asks for, as it is filled in. */
class SignInForm(val provider: SignInProvider, val method: SignInMethod) {
    private var values by mutableStateOf(method.fields.associate { it.key to it.value })

    val shown: List<SignInField> get() = method.shown(values)

    /** Every field that has to be is filled in. */
    val filled: Boolean get() = shown.all { !it.required || value(it).isNotBlank() }

    /** What `start_sign_in` is told: only the fields that show. */
    val json: Map<String, Any?>
        get() = mapOf("id" to provider.id, "method" to method.id, "values" to shown.associate { it.key to value(it).trim() })

    fun value(field: SignInField): String = values[field.key] ?: ""

    fun set(field: SignInField, value: String) {
        values = values + (field.key to value)
    }
}

/**
 * Whom an OpenCode account is signed in to, and signing it in to more: a provider is picked, then
 * how, its form is filled in, and `signIn` goes on from there.
 */
class ProviderSignIn(val signIn: AccountSignIn = AccountSignIn()) {
    /** Where adding a provider is. */
    sealed interface Page {
        data object Providers : Page
        data class Methods(val provider: SignInProvider) : Page
        /** `asks` is whether its form has anything to fill in. */
        data class Form(val form: SignInForm, val asks: Boolean) : Page
    }

    var providers by mutableStateOf<Loaded<List<SignInProvider>>>(Loaded.Loading)
        private set
    /** The pages opened from the account's, the last on top. */
    var pages by mutableStateOf<List<Page>>(emptyList())
        private set
    /** The provider that is being signed out of, by id. */
    var signingOut by mutableStateOf<String?>(null)
        private set
    /** Why the last sign-out failed. */
    var error by mutableStateOf<String?>(null)
        private set
    /** Which answer about the providers is the last, which alone is shown. */
    private var asked = 0

    val signedIn: List<SignInProvider> get() = providers.value.orEmpty().filter { it.signedIn }

    /** Reads the providers again. Those shown stay until the new ones come. */
    fun load(account: AgentAccount, server: Server, store: AppStore) {
        if (providers.value == null) providers = Loaded.Loading
        error = null
        ask(mapOf("type" to "sign_in_providers", "account" to account.json), server, store) { providers = Loaded.of(it, over = providers) }
    }

    /** Lets go of providers that are another folder's. */
    fun forget() {
        asked += 1
        providers = Loaded.Loading
        signingOut = null
        error = null
    }

    fun signOut(provider: SignInProvider, account: AgentAccount, server: Server, store: AppStore) {
        if (signingOut != null) return
        signingOut = provider.id
        error = null
        ask(mapOf("type" to "sign_out_of_provider", "account" to account.json, "provider" to provider.id), server, store) { result ->
            result.fold({ providers = Loaded.Ready(it) }, { error = result.coreError?.message })
        }
    }

    private fun ask(request: Map<String, Any?>, server: Server, store: AppStore, answered: (Result<List<SignInProvider>>) -> Unit) {
        asked += 1
        val ask = asked
        store.core.send(
            "request", mapOf("server_id" to server.id, "request" to request),
            read = { answer -> answer.objects("providers").map(::SignInProvider) },
        ) { result ->
            if (ask != asked) return@send
            signingOut = null
            answered(result)
        }
    }

    /** Opens the list of the providers. */
    fun add() {
        error = null
        pages = listOf(Page.Providers)
    }

    /** Goes on with the provider's only way to sign in, or to the ways it has. `start` starts one that asks for nothing. */
    fun pick(provider: SignInProvider, start: (SignInForm) -> Unit) {
        if (pages.lastOrNull() != Page.Providers) return
        val method = provider.methods.singleOrNull()
        if (method != null) return pick(provider, method, start)
        pages = pages + Page.Methods(provider)
    }

    fun pick(provider: SignInProvider, method: SignInMethod, start: (SignInForm) -> Unit) {
        if (pages.lastOrNull() is Page.Form) return
        val form = SignInForm(provider, method)
        val asks = form.shown.isNotEmpty()
        pages = pages + Page.Form(form, asks)
        if (!asks) start(form)
    }

    /** Back to the page before: from a sign-in's page to the form it started from, when it has one. */
    fun back(store: AppStore) {
        val form = pages.lastOrNull() as? Page.Form
        val waits = signIn.step is AccountSignIn.Step.Waiting
        signIn.leave(store)
        if (form?.asks == true && waits) return
        signIn.forgetError()
        pages = pages.dropLast(1)
    }

    /** Signs `account` in with the form; `saved` gets the saved account's id. */
    fun start(form: SignInForm, account: AgentAccount, server: Server, store: AppStore, saved: (String) -> Unit) =
        signIn.start(account, server, store, form.json, finished(account, server, store, saved))

    fun finish(account: AgentAccount, server: Server, store: AppStore, saved: (String) -> Unit) =
        signIn.finish(account, store, finished(account, server, store, saved))

    /** Goes back to the account's page, unless the sign-in's was left before, with the providers as they are now. */
    private fun finished(account: AgentAccount, server: Server, store: AppStore, saved: (String) -> Unit): (String) -> Unit {
        val page = pages.lastOrNull()
        return { id ->
            if (pages.lastOrNull() === page) pages = emptyList()
            saved(id)
            load(account.copy(id = id), server, store)
        }
    }
}
