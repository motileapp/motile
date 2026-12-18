package app.motile.sidebar

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.ThreadInfo
import app.motile.core.serverLabel
import app.motile.settings.LocalBarBack
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsLabeled
import app.motile.settings.SettingsList
import app.motile.thread.effortLabel

/**
 * What a thread's Details open from its menu: what its card says beside its row where a pointer rests on it, the project and the
 * branch or folder it works in, the model, effort and server it runs with and its pull request, in the settings' grouped list.
 */
@Composable
fun ThreadDetailsSheet(thread: ThreadInfo) {
    val store = LocalStore.current
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar(thread.title) }
        SettingsList(fits = true) {
            group {
                for ((title, value) in store.details(thread)) row {
                    SettingsLabeled(title, value, if (title == "Branch" || title == "Folder") TextOverflow.MiddleEllipsis else TextOverflow.Ellipsis)
                }
            }
        }
    }
}

/** The thread's facts, in the order its card says them. */
fun AppStore.details(thread: ThreadInfo): List<Pair<String, String>> = buildList {
    val project = project(thread.projectID)?.seen(thread)
    add("Project" to (project?.name ?: lastComponent(thread.cwd)))
    val branch = project?.branch
    if (branch != null) add("Branch" to branch) else add("Folder" to shortenedFolder(thread.cwd, server(thread.serverID)?.home ?: ""))
    add("Model" to modelLabel(thread.model, thread.agentAccount, thread.agent, thread.serverID))
    effort(thread.effort ?: "", thread.model, thread.agentAccount, thread.agent, thread.serverID)?.let { add("Reasoning" to effortLabel(it)) }
    server(thread.serverID)?.let { add("Server" to serverLabel(thread, it.shortName)) }
    project?.pullRequest(thread)?.let { add("Pull Request" to "#${it.number}") }
}
