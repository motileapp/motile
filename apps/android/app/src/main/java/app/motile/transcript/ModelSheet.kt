package app.motile.transcript

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import app.motile.LocalStore
import app.motile.core.MentionedModel
import app.motile.core.ModelInfo
import app.motile.core.ModelMention
import app.motile.core.Server
import app.motile.platform.Symbol
import app.motile.settings.Detail
import app.motile.settings.DetailRow
import app.motile.settings.LocalBarBack
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsList
import app.motile.thread.effortLabel

/**
 * What a model's chip opens, as a server's chip opens the server's sheet: the model as the thread's server runs it, in the
 * settings' grouped list, in a sheet as tall as the list.
 */
@Composable
fun ModelSheet(mentioned: MentionedModel) {
    val mention = mentioned.mention
    val offer = ModelOffer(mention, LocalStore.current.server(mentioned.serverID))
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar("Model Details") }
        SettingsList(fits = true) {
            group {
                for (detail in offer.details(mention)) row { SelectionContainer { DetailRow(detail) } }
            }
        }
    }
}

private fun ModelOffer.details(mention: ModelMention): List<Detail> = buildList {
    add(Detail("Model", name))
    add(Detail("Provider", source, Detail.Icon.AgentOf(mention.agent)))
    if (model == null) add(Detail("Runs", missing, Detail.Icon.Of(Symbol.CircleAlert)))
    efforts?.let { add(Detail("Reasoning", it, Detail.Icon.Of(Symbol.Gauge))) }
    contexts?.let { add(Detail("Context", it, Detail.Icon.Of(Symbol.Layers))) }
    accounts?.let { add(Detail("Accounts", it, Detail.Icon.Of(Symbol.UserRound))) }
    add(Detail("Mention", mention.written, Detail.Icon.Of(Symbol.Code)))
}

/**
 * What the server of a thread makes of a model a message names: its name, and the efforts, context windows and accounts it runs
 * it with, each null where there is nothing to say.
 */
class ModelOffer(mention: ModelMention, server: Server?) {
    private val offers = server?.models.orEmpty().filter { it.agent == mention.agent && it.named(mention.id) }
    val model: ModelInfo? = offers.firstOrNull()
    val name: String = model?.name ?: mention.id
    /** Its agent, with its provider where the agent runs several providers' models. */
    val source: String = listOfNotNull(mention.agent.title, model?.provider).joinToString(" · ")
    val efforts: String? = model?.efforts?.takeIf { it.isNotEmpty() }?.joinToString(", ") { effortLabel(it) }
    val contexts: String? = model?.contexts?.takeIf { it.size > 1 }?.joinToString(" or ") { it.label }

    /** The accounts that run it, when its agent has more than one. */
    val accounts: String? = server?.accounts(mention.agent).orEmpty().let { all ->
        val running = all.filter { account -> offers.any { it.runs(account) } }.map { it.name }
        if (all.size > 1 && running.isNotEmpty()) running.joinToString(", ") else null
    }

    /** What says the server doesn't run it. */
    val missing: String = "${server?.shortName ?: "This server"} doesn't run it"
}
