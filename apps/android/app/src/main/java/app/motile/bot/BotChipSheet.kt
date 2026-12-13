package app.motile.bot

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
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
import app.motile.settings.SettingsActionLabel
import app.motile.settings.SettingsBar
import app.motile.settings.SettingsLabeled
import app.motile.settings.SettingsList
import app.motile.settings.SettingsPressRow
import app.motile.theme.LocalPalette
import app.motile.theme.Palette
import app.motile.theme.TextSize
import app.motile.ui.BotFace
import app.motile.ui.Text

/** What an @mention's chip of a bot says of it: how it is, its model and its next routine, each in the list's value colour but a state that asks to be seen. */
class BotFacts(bot: BotInfo, store: AppStore, palette: Palette) {
    class Row(val label: String, val value: String, val tone: Color? = null)

    val rows: List<Row> = listOfNotNull(
        Row("State", state(bot), tone(bot, palette)),
        Row("Model", store.modelLabel(bot.chat)),
        store.server(bot.serverID)?.access?.controlsText?.takeIf { it.isNotEmpty() }?.let { Row("Controls", it) },
        nextRoutine(bot)?.let { Row("Next", it) },
    )

    companion object {
        private fun state(bot: BotInfo): String = when {
            bot.isAsleep -> "Resting"
            bot.needsYou -> "Needs you"
            !bot.running -> "Idle"
            else -> bot.working?.let { "Running $it" } ?: "Working"
        }

        private fun tone(bot: BotInfo, palette: Palette): Color? = when {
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
 * A bot's sheet, from its chip in a message, as a model's and a server's chips open theirs: its face and name in the bar, what it is
 * for under them, how it is, and the way to its chat and its settings, in the settings' grouped list and as tall as it.
 */
@Composable
fun BotChipSheet(bot: BotInfo) {
    val store = LocalStore.current
    val palette = LocalPalette.current
    val facts = BotFacts(bot, store, palette)
    Column(Modifier.fillMaxWidth()) {
        CompositionLocalProvider(LocalBarBack provides null) {
            SettingsBar(bot.name, icon = { BotFace(bot, it, moving = true) })
        }
        if (bot.description.isNotEmpty()) {
            Text(
                bot.description, Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), size = TextSize.Md,
                color = palette.mutedForeground,
            )
        }
        SettingsList(fits = true) {
            group {
                for (fact in facts.rows) row { SettingsLabeled(fact.label, fact.value, color = fact.tone) }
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
