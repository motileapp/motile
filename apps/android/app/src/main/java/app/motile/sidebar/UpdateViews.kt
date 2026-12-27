package app.motile.sidebar

import app.motile.theme.IconSize
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import android.icu.text.ListFormatter
import app.motile.core.AgentRelease
import app.motile.core.AppUpdater
import app.motile.core.SettingsEntry
import app.motile.settings.pendingTitle
import app.motile.composer.FirstThatFits
import app.motile.ui.Icon
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay
import app.motile.platform.Symbol
import app.motile.theme.TextSize
import app.motile.theme.iconSize
import app.motile.theme.Radius
import app.motile.theme.Surface
import app.motile.ui.TurningSymbol
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.RestartWhen
import app.motile.core.Server
import app.motile.core.ServerUpdate
import app.motile.theme.ControlSize
import app.motile.theme.Theme
import app.motile.ui.ActionButton
import app.motile.ui.ActionMenu
import app.motile.ui.ButtonVariant
import app.motile.ui.Spinner
import app.motile.ui.Text

/**
 * What stands at the end of a server's line: the offer to update it, the update as it goes, or
 * `otherwise`. While agents work there, the server restarts once they have finished, or at once
 * with their threads going on after.
 */
@Composable
fun ServerUpdateStatus(
    server: Server,
    /** It offers to update the server's agents too, which the server's own settings leave to the Agent Providers page. */
    agents: Boolean = true,
    variant: ButtonVariant = ButtonVariant.Secondary,
    size: ControlSize = ControlSize.Small,
    otherwise: @Composable () -> Unit,
) {
    val store = LocalStore.current
    val muted = Theme.colors.mutedForeground
    val update = store.serverUpdate(server)
    val updated = rememberUpdatedAgents(server)
    val updating = server.agentReleases.filter { it.updating }
    val failed = server.agentReleases.filter { it.failure != null }
    when {
        update != null && update.waiting && !update.restarting -> Row(
            Modifier.semantics { contentDescription = "${server.shortName} restarts once its agents have finished" },
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Waiting", size = TextSize.Xs, color = muted)
            ActionButton(
                "Restart Now", help = "Stop the agents on ${server.shortName} and restart it. Their threads continue once it is back.",
                variant = variant, size = size,
            ) {
                store.update(server, RestartWhen.Now)
            }
        }
        update != null -> Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(progress(update), style = Theme.uiDigits(TextSize.Xs), color = muted)
            Spinner(size.symbol, color = muted)
        }
        store.hasQueuedUpdate(server) -> ActionMenu("Queued", help = "${server.shortName} updates when it's back", variant = variant, size = size) {
            item("Cancel Update") { store.cancelQueuedUpdate(server) }
        }
        store.canQueueUpdate(server) -> ActionButton("Update", help = "Update ${server.shortName} when it's back", variant = variant, size = size) {
            store.queueUpdate(server)
        }
        store.isOutdated(server) && store.isBusy(server) && store.canChooseRestart(server) -> ActionMenu("Update", variant = variant, size = size) {
            item("Update When Agents Finish") { store.update(server, RestartWhen.Idle) }
            item("Update Now and Auto-Resume Agents") { store.update(server, RestartWhen.Now) }
        }
        store.isOutdated(server) -> {
            val version = store.updater.latest ?: ""
            val help = if (store.canChooseRestart(server)) {
                "Install version $version on ${server.shortName}. It restarts once no agent works there."
            } else {
                "Install version $version on ${server.shortName}. It restarts, and no agent may be working."
            }
            ActionButton("Update", help = help, variant = variant, size = size) { store.update(server) }
        }
        server.state == Server.State.ClientOutdated -> ActionButton("Update App", help = server.error, variant = variant, size = size) {
            store.updater.update()
        }
        !agents -> otherwise()
        updating.isNotEmpty() -> Row(
            Modifier.semantics { contentDescription = updating.joinToString("\n") { "${it.pendingTitle} ${it.agent.title}" } },
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val first = updating.first()
            Fitting(if (updating.size == 1) "${first.pendingTitle} ${first.agent.title}" else "Updating ${updating.size} agents", first.pendingTitle)
            Spinner(size.symbol, color = muted)
        }
        updated.isNotEmpty() && server.agentsBehind.isEmpty() -> Row(
            Modifier.semantics { contentDescription = "New threads use the new versions. Running agents keep theirs until they start again." },
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val first = updated.first()
            Icon(Symbol.CircleCheck, size.symbol, color = Theme.colors.success)
            Fitting(if (updated.size == 1) "${first.agent.title} ${first.version?.let { "v$it" } ?: "updated"}" else "${updated.size} agents updated", "Updated")
        }
        // What failed is said in full on the Agent Providers page, which tries it again.
        failed.isNotEmpty() -> ActionButton(
            "Failed", Symbol.TriangleAlert, help = failedHelp(failed, server), variant = variant, size = size, tint = Theme.colors.warning,
        ) {
            SettingsEntry.all.firstOrNull { it.id == "agent-accounts" }?.let(store::openFoundSetting)
        }
        server.agentsBehind.isNotEmpty() && server.state == Server.State.Connected -> {
            val versions = joined(server.agentsBehind.map { "${it.agent.title} v${it.latest ?: ""}" })
            ActionButton("Update", help = "Update $versions on ${server.shortName}", variant = variant, size = size) {
                for (release in server.agentsBehind) store.updateAgent(release.agent, server)
            }
        }
        else -> otherwise()
    }
}

/** The server's agents whose updates just finished, said for a moment. */
@Composable
private fun rememberUpdatedAgents(server: Server): List<AgentRelease> {
    var updated by remember(server.id) { mutableStateOf(emptyList<AgentRelease>()) }
    val before = remember(server.id) { arrayOf(server.agentReleases) }
    LaunchedEffect(server.agentReleases) {
        val previous = before[0]
        before[0] = server.agentReleases
        val done = server.agentReleases.filter { release -> release.update == null && previous.any { it.agent == release.agent && it.updating } }
        if (done.isNotEmpty()) updated = updated.filter { old -> done.none { it.agent == old.agent } } + done
    }
    LaunchedEffect(updated) {
        if (updated.isEmpty()) return@LaunchedEffect
        delay(4_000)
        updated = emptyList()
    }
    return updated
}

/** `text`, or `short` where the line has no room for it. */
@Composable
private fun Fitting(text: String, short: String) {
    val muted = Theme.colors.mutedForeground
    FirstThatFits(
        Modifier,
        { Text(text, size = TextSize.Xs, color = muted, maxLines = 1) },
        { Text(short, size = TextSize.Xs, color = muted, maxLines = 1) },
    )
}

private fun failedHelp(failed: List<AgentRelease>, server: Server): String {
    val names = joined(failed.map { "${it.agent.title}'s" })
    return "$names ${if (failed.size == 1) "update" else "updates"} on ${server.shortName} didn't work. See why in the Agent Providers settings."
}

private fun joined(names: List<String>): String = ListFormatter.getInstance().format(names)

internal fun progress(update: ServerUpdate): String {
    if (update.restarting) return "Restarting"
    val fraction = update.fraction ?: return "Updating"
    return "Updating ${(fraction * 100).toInt()}%"
}

/** A new version of the client: the offer, the download as it goes, and Android's installer that finishes it. */
@Composable
fun AppUpdateRow(updater: AppUpdater, modifier: Modifier = Modifier, variant: ButtonVariant = ButtonVariant.Secondary, size: ControlSize = ControlSize.Small) {
    val colors = Theme.colors
    // The user may have let the client install in the system's settings meanwhile.
    LifecycleResumeEffect(updater) {
        updater.readPermission()
        onPauseOrDispose {}
    }
    when (val state = updater.state) {
        AppUpdater.State.Idle -> if (updater.checking) UpdateLine("Checking for updates", Symbol.RefreshCw, modifier, turning = true)
        AppUpdater.State.UpToDate -> UpdateLine("Up to date", Symbol.CircleCheck, modifier, tint = colors.success)
        is AppUpdater.State.Available -> UpdateLine("v${state.version} is available", Symbol.CircleArrowDown, modifier, tint = colors.success) {
            // Android lets a client install what it downloads once the user allows it in its settings.
            val title = if (updater.canInstall || updater.obstacle != null) "Update" else "Allow and Update"
            ActionButton(title, variant = variant, size = size) { updater.install() }
        }
        is AppUpdater.State.Downloading -> Column(modifier, verticalArrangement = Arrangement.spacedBy(5.dp)) {
            UpdateLine("Downloading v${state.version}", Symbol.CircleArrowDown, tint = colors.foreground) {
                Text("${(state.fraction * 100).toInt()}%", style = Theme.uiDigits(TextSize.Xs), color = colors.mutedStrongerForeground)
                ActionButton(icon = Symbol.X, help = "Cancel the download", size = size) { updater.cancelDownload() }
            }
            UpdateProgress(state.fraction)
        }
        is AppUpdater.State.Installing -> UpdateLine("Installing v${state.version}", Symbol.CircleArrowDown, modifier, tint = colors.foreground) {
            Spinner(ControlSize.Small.symbol, color = colors.mutedForeground)
        }
        is AppUpdater.State.Failed -> Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            UpdateLine("The update didn’t work", Symbol.TriangleAlert) {
                ActionButton("Try Again", size = ControlSize.Small, pending = updater.checking) { updater.retry() }
            }
            Text(state.message, size = TextSize.Xs, color = colors.mutedForeground)
        }
    }
}

/** How far a download is, as a bar across the shelf. */
@Composable
fun UpdateProgress(fraction: Double) {
    Box(Modifier.fillMaxWidth().height(3.dp).clip(RoundedCornerShape(Radius.xs)).background(Surface.Background.color(Surface.Layer.Control))) {
        Box(Modifier.fillMaxWidth(fraction.toFloat().coerceIn(0f, 1f)).fillMaxHeight().background(Theme.colors.mutedForeground))
    }
}

@Composable
fun UpdateLine(
    text: String,
    symbol: Symbol,
    modifier: Modifier = Modifier,
    tint: Color = Theme.colors.mutedForeground,
    turning: Boolean = false,
    trailing: @Composable RowScope.() -> Unit = {},
) {
    Row(modifier.fillMaxWidth().heightIn(min = ControlSize.Small.height), horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
        UpdateLabel(text, symbol, tint, turning, Modifier.weight(1f))
        trailing()
    }
}

/** What an update is at, after its symbol. */
@Composable
fun UpdateLabel(text: String, symbol: Symbol, tint: Color = Theme.colors.mutedForeground, turning: Boolean = false, modifier: Modifier = Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
        ShelfLineMark { TurningSymbol(symbol, turning, IconSize.Sm, color = tint) }
        Text(text, size = TextSize.Xs, weight = FontWeight.Medium, maxLines = 1)
    }
}
