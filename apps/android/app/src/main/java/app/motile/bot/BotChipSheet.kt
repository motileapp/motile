package app.motile.bot

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import app.motile.LocalStore
import app.motile.core.AppStore
import app.motile.core.BotInfo
import app.motile.core.Selection
import app.motile.core.openBotSettings
import app.motile.platform.Symbol
import app.motile.settings.LocalBarBack
import app.motile.settings.RowText
import app.motile.settings.SettingsActionLabel
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsLabeled
import app.motile.settings.SettingsList
import app.motile.settings.SettingsPressRow
import app.motile.theme.IconSize
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.thread.effortLabel
import app.motile.ui.Icon

/**
 * What a bot's sheet says of it: how it is, the model, effort and access it runs with, its server and its next routine, each in the
 * list's value colour but a state that asks to be seen.
 */
class BotFacts(bot: BotInfo, store: AppStore, palette: Palette) {
    class Row(val label: String, val value: String, val tone: Color? = null, val symbol: Symbol? = null)

    val rows: List<Row> = listOfNotNull(
        Row("State", state(bot), tone(bot, palette)),
        Row("Model", store.modelLabel(bot.chat)),
        store.effort(bot.chat.effort, bot.chat.model, bot.chat.agentAccount, bot.chat.agent, bot.serverID)?.let { Row("Reasoning", effortLabel(it)) },
        Row("Access", bot.chat.access.label),
        store.server(bot.serverID)?.let { Row("Server", it.shortName, symbol = it.icon.symbol) },
        nextRoutine(bot)?.let { Row("Next", it) },
    )

    companion object {
        fun state(bot: BotInfo): String = when {
            bot.isAsleep -> "Resting"
            bot.needsYou -> "Needs you"
            !bot.running -> "Idle"
            else -> bot.working?.let { "Running $it" } ?: "Working"
        }

        fun tone(bot: BotInfo, palette: Palette): Color? = when {
            bot.needsYou -> palette.warning
            bot.running -> palette.process
            else -> null
        }

        /** "Check the deploys · today at 9:00": the routine that runs soonest. */
        fun nextRoutine(bot: BotInfo): String? {
            val next = bot.routines.filter { it.nextAt != null && it.nextText != null }.minByOrNull { it.nextAt ?: 0.0 } ?: return null
            val text = next.nextText ?: return null
            return "${next.name} · ${text.removePrefix("Next: ")}"
        }
    }
}

/** Opens the bot's own chat from its chip. */
fun AppStore.openChat(bot: BotInfo) {
    chipBotID = null
    select(Selection.Thread(bot.chatID))
}

/**
 * A bot's sheet, from its chip in a message or its Details, as a model's and a server's chips open theirs: its name in the bar with
 * what it is for under it, what its card says where a pointer rests on it, and the way to its chat and its settings, in the settings'
 * grouped list and as tall as it.
 */
@Composable
fun BotChipSheet(bot: BotInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val facts = BotFacts(bot, store, palette)
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) { SettingsBar(bot.name, subtitle = bot.description.ifEmpty { null }) }
        SettingsList(fits = true) {
            group {
                for (fact in facts.rows) row { Fact(fact) }
            }
            group {
                row { SettingsPressRow({ store.openChat(bot) }) { SettingsActionLabel("Open Chat", Symbol.MessageSquare) } }
                row {
                    SettingsPressRow({
                        store.chipBotID = null
                        store.openBotSettings(bot)
                    }) { SettingsActionLabel("Bot Settings", Symbol.Settings) }
                }
            }
        }
    }
}

/** A fact's row: its value after its name, with its symbol before the value where it has one. */
@Composable
private fun Fact(fact: BotFacts.Row) {
    val symbol = fact.symbol ?: return SettingsLabeled(fact.label, fact.value, color = fact.tone)
    val color = fact.tone ?: LocalPalette.current.mutedForeground
    SettingsLabeled(fact.label) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(symbol, IconSize.Md, color = color)
            RowText(fact.value, color = color, maxLines = 1)
        }
    }
}
