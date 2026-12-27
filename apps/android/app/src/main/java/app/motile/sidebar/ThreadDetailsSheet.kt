package app.motile.sidebar

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.ThreadInfo
import app.motile.core.serverLabel
import app.motile.platform.Symbol
import app.motile.settings.Detail
import app.motile.settings.DetailRow
import app.motile.settings.LocalBarBack
import app.motile.settings.ROW_TEXT
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsList
import app.motile.settings.SettingsRow
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.thread.effortLabel
import app.motile.thread.effortSymbol
import app.motile.ui.BalancedText
import app.motile.ui.color

/**
 * What a thread's Details open from its menu: what its card says beside its row where a pointer rests on it, its whole title,
 * the project and the branch or folder it works in, the model, effort and server it runs with and its pull request, in the settings'
 * grouped list.
 */
@Composable
fun ThreadDetailsSheet(thread: ThreadInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar("Thread Details") }
        SettingsList(fits = true) {
            group {
                row { SettingsRow { BalancedText(thread.title, size = ROW_TEXT) } }
                for (detail in store.details(thread, palette)) row { DetailRow(detail) }
            }
        }
    }
}

/** The thread's facts, in the order its card says them. */
fun AppStore.details(thread: ThreadInfo, palette: Palette): List<Detail> = buildList {
    val project = project(thread.projectID)?.seen(thread)
    add(Detail("Project", project?.name ?: lastComponent(thread.cwd), Detail.Icon.ProjectOf(project)))
    val branch = project?.branch
    if (project != null && branch != null) {
        add(Detail("Branch", branch, Detail.Icon.Of(project.checkoutSymbol)))
    } else {
        add(Detail("Folder", shortenedFolder(thread.cwd, server(thread.serverID)?.home ?: ""), Detail.Icon.Of(Symbol.Folder)))
    }
    val ran = thread.ran
    add(Detail("Model", modelLabel(thread), Detail.Icon.AgentOf(ran.agent)))
    effort(ran.effort ?: "", ran.model, ran.account, ran.agent, thread.serverID)?.let {
        add(Detail("Reasoning", effortLabel(it), Detail.Icon.Of(effortSymbol(it))))
    }
    server(thread.serverID)?.let { add(Detail("Server", serverLabel(thread, it.shortName), Detail.Icon.Of(it.icon.symbol))) }
    project?.pullRequest(thread)?.let { add(Detail("Pull Request", "#${it.number}", Detail.Icon.Of(it.state.symbol, it.state.color(palette)))) }
}
