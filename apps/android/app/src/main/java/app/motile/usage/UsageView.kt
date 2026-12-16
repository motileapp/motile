package app.motile.usage

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.Loaded
import app.motile.core.Server
import app.motile.core.UsageModel
import app.motile.theme.LocalPalette
import app.motile.theme.TextSize
import app.motile.theme.Theme
import app.motile.ui.Check
import app.motile.ui.Spinner
import app.motile.ui.Text
import app.motile.ui.edgeFade

/** The servers as the menu that picks them lists them, each checked when it is picked. */
fun UsageModel.serverChecks(all: List<Server>): List<Check> =
    all.map { server -> Check(server.id, server.shortName, server.id in servers) { toggle(server, all) } }

/** What the open tab shows, in a column that doesn't grow past a width. The page fades under what is pinned over it. */
@Composable
fun UsageContent(model: UsageModel, modifier: Modifier = Modifier, margin: Dp = 24.dp, top: Dp = 20.dp) {
    val scroll = rememberScrollState()
    val letGo = remember { mutableIntStateOf(0) }
    val under = LocalPalette.current.background
    Box(
        modifier.fillMaxSize().edgeFade(above = { scroll.value.toFloat() }, below = { 0f }, fill = under).lettingGo(letGo).verticalScroll(scroll),
        contentAlignment = Alignment.TopCenter,
    ) {
        CompositionLocalProvider(LocalLetGo provides letGo) {
            Column(
                Modifier.widthIn(max = Theme.contentWidth).fillMaxWidth().padding(start = margin, end = margin, top = top, bottom = 80.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                when (model.tab) {
                    // `LimitsList` shows it, as groups of its own.
                    UsageModel.Tab.Limits -> Unit
                    UsageModel.Tab.Activity -> when (val activity = model.activity) {
                        Loaded.Loading -> UsageLoading()
                        is Loaded.Failed -> UsageNote(activity.message)
                        is Loaded.Ready -> ActivityView(activity.value, model.period)
                    }
                    UsageModel.Tab.Spend -> when (val spending = model.spending) {
                        Loaded.Loading -> UsageLoading()
                        is Loaded.Failed -> UsageNote(spending.message)
                        is Loaded.Ready -> SpendingView(spending.value, model.measure, { model.measure = it }, model.period)
                    }
                }
            }
        }
    }
}

/** A line for each connected server older than `version`, apart from the page, so that a change of the servers leaves the page alone. */
@Composable
internal fun OutdatedServers(version: Int, size: TextSize, line: (String) -> String) {
    val outdated = LocalStore.current.servers.filter { it.state == Server.State.Connected && it.protocolVersion < version }
    val color = LocalPalette.current.mutedForeground
    for (server in outdated) Text(line(server.shortName), size = size, color = color)
}

/** Keeps the core following the account's gateway while the view shows, so that its accounts are known. */
@Composable
fun WatchesGateway() {
    val gateway = LocalStore.current.gateway
    DisposableEffect(gateway) {
        gateway.watch(true)
        onDispose { gateway.watch(false) }
    }
}

@Composable
internal fun UsageLoading() {
    Box(Modifier.fillMaxWidth().heightIn(min = 240.dp), contentAlignment = Alignment.Center) {
        Spinner(color = LocalPalette.current.mutedForeground)
    }
}

/** Why a tab has nothing to show. */
@Composable
fun UsageNote(text: String) {
    Box(Modifier.fillMaxWidth().heightIn(min = 240.dp), contentAlignment = Alignment.Center) {
        Text(text, size = TextSize.Xs, color = LocalPalette.current.mutedForeground, align = TextAlign.Center)
    }
}
