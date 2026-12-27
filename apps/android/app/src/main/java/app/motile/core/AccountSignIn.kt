package app.motile.core

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.motile.platform.Platform

/** What the page of a sign-in ends with, which finishes it. */
enum class SignInEnd(val raw: String) {
    /** A code to paste, or for one with a code of its own, that code entered on the page. */
    Code("code"),
    /** An address that may not open, which is pasted whole. */
    Address("address"),
    /** Nothing: the sign-in finishes by itself. */
    Nothing("nothing");

    companion object {
        fun of(raw: String?): SignInEnd = entries.firstOrNull { it.raw == raw } ?: Code
    }
}

/**
 * Signing an account in from its sheet: its server runs the CLI's sign-in and the user signs in
 * on the page it links to. Claude Code's and Antigravity's pages show a code to paste here; Codex's
 * takes the code shown here, and the sign-in finishes by itself once it was entered. OpenCode's end
 * in any of these ways, or need no page at all. Signing in saves the account too.
 */
class AccountSignIn {
    sealed interface Step {
        data object Idle : Step
        data object Starting : Step
        /** `deviceCode` is the code to enter on the page, where it asks for one; `notice` what its provider has the user know first. */
        data class Waiting(
            val id: String, val url: String, val deviceCode: String?, val end: SignInEnd = SignInEnd.Code, val notice: String? = null,
        ) : Step {
            val finishesItself: Boolean get() = deviceCode != null || end == SignInEnd.Nothing
            /** The page opens as soon as it is known, unless the user has something to read or copy first. */
            val opensItself: Boolean get() = deviceCode == null && notice == null

            companion object {
                /** The page a `sign_in_link` gives, if it gives one. */
                fun of(answer: JSON): Waiting? {
                    val url = answer.string("url").takeIf { it.isNotEmpty() } ?: return null
                    val end = SignInEnd.of(answer.optionalString("ends_with"))
                    return Waiting(answer.string("id"), url, answer.optionalString("code"), end, answer.optionalString("notice"))
                }
            }
        }
        data class SignedIn(val who: String) : Step
    }

    var step by mutableStateOf<Step>(Step.Idle)
        private set
    var finishing by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var code by mutableStateOf("")
    private var serverID = ""
    /** Who signed in before this sign-in, who still is if it fails. */
    private var before: Step = Step.Idle
    /** Which start the server's answer is to: one that was left before it came isn't gone on with. */
    private var starts = 0

    /** It started and hasn't finished yet. */
    val pending: Boolean get() = step == Step.Starting || step is Step.Waiting

    /** It waits for what the page ends with to be pasted here. */
    val pastesCode: Boolean get() = (step as? Step.Waiting)?.finishesItself == false

    val canFinish: Boolean
        get() {
            if (finishing) return false
            if ((step as? Step.Waiting)?.finishesItself == true) return true
            return code.isNotBlank()
        }

    /**
     * Starts the sign-in, to `provider` for OpenCode; one that finishes by itself or needs no page
     * saves `account` and hands `saved` its id.
     */
    fun start(account: AgentAccount, server: Server, store: AppStore, provider: Map<String, Any?>? = null, saved: (String) -> Unit) {
        if (step == Step.Starting) return
        val signedIn = step
        cancel(store)
        if (signedIn is Step.SignedIn) before = signedIn
        serverID = server.id
        step = Step.Starting
        error = null
        val start = starts
        val request = buildMap {
            put("type", "start_sign_in")
            put("account", account.json)
            provider?.let { put("provider", it) }
        }
        store.core.send("request", mapOf("server_id" to server.id, "request" to request)) { result ->
            val answer = result.getOrNull()
            if (start != starts) {
                if (answer != null) left(answer, server, store, saved)
                return@send
            }
            if (answer == null) return@send fail(result.coreError?.message ?: "The sign-in couldn't be started.")
            if (answer.string("type") == SIGNED_IN) return@send signedIn(answer, account, saved)
            val waiting = Step.Waiting.of(answer) ?: return@send fail("${account.agent.title} didn't give a page to sign in on.")
            step = waiting
            if (waiting.opensItself) Platform.open(waiting.url)
            if (waiting.finishesItself) finish(account, store, saved)
            else if (waiting.end == SignInEnd.Address) watch(waiting, account, store, saved)
        }
    }

    /** Waits for a page whose address opens after all, as in a browser on the server itself, while it can still be pasted. */
    private fun watch(waiting: Step.Waiting, account: AgentAccount, store: AppStore, saved: (String) -> Unit) {
        val request = mapOf("type" to "finish_sign_in", "id" to waiting.id, "code" to "", "account" to account.json)
        store.core.send("request", mapOf("server_id" to serverID, "request" to request)) { result ->
            if ((step as? Step.Waiting)?.id != waiting.id) return@send
            val refusal = result.coreError?.message
            if (refusal?.contains(STILL_WAITING) == true) return@send watch(waiting, account, store, saved)
            val answer = result.getOrElse {
                if (!finishing && refusal?.endsWith(OVER) == true) refused(refusal)
                return@send
            }
            signedIn(answer, account, saved)
        }
    }

    /** What came of a sign-in that was left while it started: its page isn't waited for, but an account it saved is. */
    private fun left(answer: JSON, server: Server, store: AppStore, saved: (String) -> Unit) {
        if (answer.string("type") == SIGNED_IN) return saved(answer.string("account"))
        Step.Waiting.of(answer)?.let { stop(it, server.id, store) }
    }

    /**
     * Hands what the page ended with to the sign-in, or waits for one that finishes by itself, and
     * saves `account` with it; `saved` gets the saved account's id.
     */
    fun finish(account: AgentAccount, store: AppStore, saved: (String) -> Unit) {
        val waiting = step as? Step.Waiting ?: return
        if (!canFinish) return
        finishing = true
        error = null
        val request = mapOf("type" to "finish_sign_in", "id" to waiting.id, "code" to code.trim(), "account" to account.json)
        store.core.send("request", mapOf("server_id" to serverID, "request" to request)) { result ->
            if ((step as? Step.Waiting)?.id != waiting.id) return@send
            finishing = false
            val refusal = result.coreError?.message
            if (waiting.finishesItself && refusal?.contains(STILL_WAITING) == true) return@send finish(account, store, saved)
            val answer = result.getOrElse { return@send refused(refusal ?: "The sign-in didn't finish. Sign in again.") }
            signedIn(answer, account, saved)
        }
    }

    private fun signedIn(answer: JSON, account: AgentAccount, saved: (String) -> Unit) {
        code = ""
        finishing = false
        error = null
        step = Step.SignedIn(AgentAccount.who(answer.optionalString("email"), answer.optionalString("plan")) ?: account.agent.title)
        saved(answer.string("account"))
    }

    /** A sign-in that is over says so; one refused for the account it would save waits for the code again. */
    private fun refused(message: String) {
        if (!message.endsWith(OVER)) {
            error = message
            return
        }
        code = ""
        fail(message)
    }

    /** Stops a sign-in that waits for its code, as closing the sheet or changing the folder does. */
    fun cancel(store: AppStore) {
        (step as? Step.Waiting)?.let { stop(it, serverID, store) }
        starts += 1
        step = Step.Idle
        before = Step.Idle
        finishing = false
        code = ""
        error = null
    }

    /** Stops a sign-in that hasn't finished, as going back from its page does: who was signed in before still is. */
    fun leave(store: AppStore) {
        if (!pending) return
        val signedIn = before
        cancel(store)
        step = signedIn
    }

    fun forgetError() {
        error = null
    }

    private fun stop(waiting: Step.Waiting, serverID: String, store: AppStore) {
        store.core.send("request", mapOf("server_id" to serverID, "request" to mapOf("type" to "cancel_sign_in", "id" to waiting.id)))
    }

    private fun fail(message: String) {
        step = before
        error = message
    }

    companion object {
        /** What the server says while a sign-in that finishes by itself hasn't yet, which is asked again. */
        private const val STILL_WAITING = " is still waiting"
        /** How it ends what it says of a sign-in that is over. */
        private const val OVER = "Sign in again."
        private const val SIGNED_IN = "signed_in"

        /** Whose page a sign-in of the agent opens. */
        fun page(agent: Agent): String = when (agent) {
            Agent.Claude -> "Claude's sign-in page"
            Agent.Codex -> "OpenAI's sign-in page"
            Agent.Antigravity -> "Google's sign-in page"
            Agent.OpenCode -> "the provider's sign-in page"
        }
    }
}
