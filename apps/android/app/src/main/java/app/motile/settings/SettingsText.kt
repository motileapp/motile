package app.motile.settings

import android.text.format.Formatter
import app.motile.core.AgentAccount
import app.motile.core.AppStore
import app.motile.core.Server
import app.motile.core.ServerSync
import app.motile.core.Time
import app.motile.platform.Platform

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
            Server.State.ClientOutdated -> "App Outdated"
            Server.State.ServerOutdated -> "Outdated"
        }
    }

const val AVAILABILITY_CAPTION = "A server that is sometimes on shows as off while it can't be reached, with its threads as they last were."

/** The line under a server, with when it last synced unless it is syncing now. */
fun ServerSync.line(now: Double): String {
    val syncedAt = syncedAt?.takeIf { state != ServerSync.State.Copying } ?: return text
    val ago = Time.ago(syncedAt, now)
    val whenSynced = if (ago == "now") "just now" else "$ago ago"
    return if (state == ServerSync.State.Synced) "$text $whenSynced" else "$text · synced $whenSynced"
}

val Server.installedAgents: String
    get() {
        val named = agents.entries.sortedBy { it.key.raw }.map { "${it.key.title} ${it.value}" }
        return if (named.isEmpty()) "no agent installed" else named.joinToString(", ")
    }

/** Why its accounts can't be shown or changed, if they can't. */
val Server.accountsUnavailable: String?
    get() {
        if (state != Server.State.Connected) return settingsDescription
        if (!switchesAccounts) return "Update it to give its agents more accounts"
        return null
    }

val Server.textModelName: String
    get() = models.firstOrNull { it.id == textModel }?.name ?: "Automatic"

/** "Claude Code · Work". The Gateway account has no name of its own to show: the gateway's symbol after its agent's says it. */
val AgentAccount.settingsTitle: String
    get() = if (gateway) agent.title else "${agent.title} · $name"

/** It signs in with no sign-in and no variables, so nothing works until it is signed in. */
val AgentAccount.needsSignIn: Boolean
    get() = !gateway && email == null && variables.isEmpty()

/** What signing it in is called, or null for the gateway's, which signs in on the gateway. */
val AgentAccount.signInLabel: String?
    get() = if (gateway) null else if (email == null) "Sign In" else "Sign In Again"

/** What its chip says beside its name while nothing works until it is signed in. */
val AgentAccount.signInWarning: String?
    get() = if (needsSignIn) "Not signed in" else null

/** Null when there is nothing to say: a default account that isn't signed in says so in its chip. */
fun AgentAccount.settingsDescription(isDefault: Boolean): String? {
    val who = when {
        gateway -> "Works through your gateway's accounts"
        email != null -> listOfNotNull(email, plan).joinToString(" · ")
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
