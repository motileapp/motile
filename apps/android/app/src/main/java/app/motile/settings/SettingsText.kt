package app.motile.settings

import android.text.format.Formatter
import app.motile.core.AgentAccount
import app.motile.core.AgentRelease
import app.motile.core.AppStore
import app.motile.core.ModelInfo
import app.motile.core.Server
import app.motile.core.ServerSync
import app.motile.core.Time
import app.motile.core.WriterPick
import app.motile.core.WriterPurpose
import app.motile.platform.Platform
import app.motile.thread.effortLabel

// What the settings say of a server, an account and the images kept here.

val Server.settingsDescription: String
    get() {
        if (deleting) return "Deleting"
        if (state != Server.State.Connected) return stateLabel
        return "Connected · Version $version · $installedAgents"
    }

val Server.stateLabel: String
    get() = when (state) {
        Server.State.Connected -> "Connected"
        Server.State.Connecting -> "Connecting"
        Server.State.Disconnected -> "Offline"
        Server.State.Refused -> "This server no longer accepts this ${Platform.device}"
        Server.State.Off -> offLabel
        Server.State.ClientOutdated -> "Update the app to connect"
        Server.State.ServerOutdated -> "Update it to connect"
    }

/** What a server out of reach is called: "Off" when it is sometimes on. */
val Server.offlineWord: String
    get() = if (state == Server.State.Off) "Off" else "Offline"

/** "Off", and when the client last had it, once that is a while ago. */
val Server.offLabel: String
    get() {
        val since = offlineSince?.takeIf { Time.now() - it >= 60 } ?: return "Off"
        return "Off · Seen ${Time.ago(since)} ago"
    }

/** The word or two in the chip by its name. */
val Server.statusLabel: String
    get() {
        if (deleting) return "Deleting"
        return when (state) {
            Server.State.Connected -> "Connected"
            Server.State.Connecting -> "Connecting"
            Server.State.Disconnected -> "Offline"
            Server.State.Refused -> "Refused"
            Server.State.Off -> offLabel
            Server.State.ClientOutdated -> "App outdated"
            Server.State.ServerOutdated -> "Outdated"
        }
    }

const val AVAILABILITY_CAPTION = "A server that is always on never goes to sleep by itself. One that is sometimes on may while no agent works there, and shows as off while it can't be reached, with its threads as they last were."

/** The line under a server, with when it last synced unless it is syncing now. */
fun ServerSync.line(now: Double): String {
    val syncedAt = syncedAt?.takeIf { state != ServerSync.State.Copying } ?: return text
    val ago = Time.ago(syncedAt, now)
    val whenSynced = if (ago == "now") "just now" else "$ago ago"
    return if (state == ServerSync.State.Synced) "$text $whenSynced" else "$text · Synced $whenSynced"
}

val Server.installedAgents: String
    get() {
        val named = agents.entries.sortedBy { it.key.raw }.map { "${it.key.title} ${it.value}" }
        return if (named.isEmpty()) "no provider installed" else named.joinToString(", ")
    }

/** Why its accounts can't be shown or changed, if they can't. */
val Server.accountsUnavailable: String?
    get() {
        if (state != Server.State.Connected) return settingsDescription
        if (!switchesAccounts) return "Update it to give its providers more accounts"
        return null
    }

fun Server.writer(purpose: WriterPurpose): WriterPick = when (purpose) {
    WriterPurpose.Text -> textWriter
    WriterPurpose.Dictation -> dictationWriter
    WriterPurpose.Ask -> askWriter
}

fun Server.writerModel(purpose: WriterPurpose): ModelInfo? = models.firstOrNull { it.id == writer(purpose).model }

fun Server.writerModelName(purpose: WriterPurpose): String = writerModel(purpose)?.nameWithProvider ?: "Automatic"

/** The efforts the picked model writes at, "" for automatic first. Only automatic without a picked model, as the server's pick decides what it runs at. */
fun Server.writerEfforts(purpose: WriterPurpose): List<String> = listOf("") + (writerModel(purpose)?.writerEfforts ?: emptyList())

fun Server.writerEffort(purpose: WriterPurpose): String = writer(purpose).effort ?: ""

/** "Claude Opus 5.5 · High", or "Automatic". */
fun Server.writerSummary(purpose: WriterPurpose): String {
    val effort = writerEffort(purpose)
    if (effort.isEmpty()) return writerModelName(purpose)
    return "${writerModelName(purpose)} · ${writerEffortLabel(effort)}"
}

fun writerEffortLabel(effort: String): String = if (effort.isEmpty()) "Automatic" else effortLabel(effort)

val WriterPurpose.title: String
    get() = when (this) {
        WriterPurpose.Text -> "Model"
        WriterPurpose.Dictation -> "Dictation Cleanup"
        WriterPurpose.Ask -> "Ask AI"
    }

val WriterPurpose.caption: String
    get() = when (this) {
        WriterPurpose.Text -> "The model that writes thread titles, branch names, commit messages and pull requests"
        WriterPurpose.Dictation -> "The model that cleans up what you dictate"
        WriterPurpose.Ask -> "The model that reads what you ask in the command panel"
    }

/** What its row says under the agent's name: "v0.176.0 · v0.177.3 is available", "Updating to v0.177.3", "Not installed". */
val AgentRelease.settingsDescription: String
    get() {
        val latest = latest?.let { "v$it" }
        val version = version ?: return if (updating) "Installing" else "Not installed"
        if (updating) return latest?.let { "Updating to $it" } ?: "Updating"
        if (latest == null) return "v$version"
        if (!behind) return "v$version · Up to date"
        if (updateCommand == null) return "v$version · $latest is available. Update it the way you installed it."
        return "v$version · $latest is available"
    }

/** What its button is called, or null when it has none: it is up to date, or the server can't update it. */
val AgentRelease.actionTitle: String?
    get() {
        if (updateCommand == null) return null
        if (failure != null) return "Try Again"
        if (version == null) return "Install"
        return if (behind || updating) "Update" else null
    }

val AgentRelease.pendingTitle: String
    get() = if (version == null) "Installing" else "Updating"

/** The chip beside its name after an update that failed. */
val AgentRelease.failureWarning: String?
    get() = when {
        failure == null -> null
        version == null -> "Install failed"
        else -> "Update failed"
    }

/** "Claude Code · Work". The Gateway account has no name of its own to show: the gateway's symbol after its agent's says it. */
val AgentAccount.settingsTitle: String
    get() = if (gateway) agent.title else "${agent.title} · $name"

/** Nothing works until it is signed in: its sign-in stopped working, or it has none and no variables. OpenCode's free models work without one. */
val AgentAccount.needsSignIn: Boolean
    get() = signInAgain || (!gateway && email == null && variables.isEmpty() && !agent.signsInToProviders)

/** What signing it in is called, or null for the gateway's, which signs in on the gateway. */
val AgentAccount.signInLabel: String?
    get() = when {
        gateway -> null
        agent.signsInToProviders -> "Add a Provider"
        email == null && !signInAgain -> "Sign In"
        else -> "Sign In Again"
    }

/** What its chip says beside its name while nothing works until it is signed in. */
val AgentAccount.signInWarning: String?
    get() = when {
        signInAgain -> "Sign in again"
        needsSignIn -> "Not signed in"
        else -> null
    }

/** Null when there is nothing to say: a default account that isn't signed in says so in its chip. */
fun AgentAccount.settingsDescription(isDefault: Boolean): String? {
    val who = when {
        gateway -> "Works through your gateway's accounts"
        signedInAs != null -> signedInAs
        variables.isNotEmpty() -> "Signs in with its variables"
        else -> null
    }
    val parts = listOfNotNull(if (isDefault) "Default" else null, who, folder.takeIf { !gateway && it.isNotEmpty() })
    return parts.takeIf { it.isNotEmpty() }?.joinToString(" · ")
}

/** The servers keep every image and video; the ones kept here only make threads open with them. */
val AppStore.mediaStorageDescription: String
    get() {
        if (mediaStorage == null) return "Kept on this ${Platform.device} so threads open with them"
        return "$mediaStorageUsed on this ${Platform.device}. Your servers keep them all."
    }

val AppStore.mediaStorageUsed: String
    get() {
        val storage = mediaStorage ?: return ""
        return "${bytes(storage.used)} of ${bytes(storage.limit)}"
    }

private fun bytes(count: Long): String = Formatter.formatFileSize(Platform.context, count)

fun steersDescription(steers: Boolean): String =
    if (steers) "The agent reads it at once, in the turn that runs." else "Waits for the turn to end and starts the next one."
