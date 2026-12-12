package app.motile.transcript

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import app.motile.LocalStore
import app.motile.core.MentionedModel
import app.motile.core.ModelInfo
import app.motile.core.ModelMention
import app.motile.core.Server
import app.motile.settings.LocalBarBack
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsLabeled
import app.motile.settings.SettingsList
import app.motile.thread.effortLabel
import app.motile.ui.AgentIcon

/**
 * What a model's chip opens, as a server's chip opens the server's sheet: the model as the thread's server runs it, in the
 * settings' grouped list, in a sheet titled with its agent's logo and its name, and as tall as the list.
 */
@Composable
fun ModelSheet(mentioned: MentionedModel) {
    val mention = mentioned.mention
    val offer = ModelOffer(mention, LocalStore.current.server(mentioned.serverID))
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) {
            SettingsBar(offer.name, icon = { AgentIcon(mention.agent, size = it) })
        }
        SettingsList(fits = true) {
            group {
                for ((title, value) in offer.rows(mention)) row {
                    SelectionContainer { SettingsLabeled(title, value, TextOverflow.MiddleEllipsis) }
                }
            }
        }
    }
}

private fun ModelOffer.rows(mention: ModelMention): List<Pair<String, String>> = buildList {
    add("Agent" to mention.agent.title)
    if (model == null) add("Runs" to missing)
    efforts?.let { add("Reasoning" to it) }
    contexts?.let { add("Context" to it) }
    accounts?.let { add("Accounts" to it) }
    add("Mention" to mention.written)
}

/**
 * What the server of a thread makes of a model a message names: its name, and the efforts, context windows and accounts it runs
 * it with, each null where there is nothing to say.
 */
class ModelOffer(mention: ModelMention, server: Server?) {
    private val offers = server?.models.orEmpty().filter { it.agent == mention.agent && it.named(mention.id) }
    val model: ModelInfo? = offers.firstOrNull()
    val name: String = model?.name ?: mention.id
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
